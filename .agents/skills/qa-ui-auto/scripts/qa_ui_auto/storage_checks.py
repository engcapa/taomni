"""V3 renderer observations. Reports contain only counters and booleans."""

import json
import platform
from .deadline import budget_time as time


def native_verbs():
    return {
        "assert_storage_quiet": native_quiet,
        "storage_fixture": native_fixture,
        "assert_storage_scopes": native_scopes,
    }


def require(ok, reason):
    if not ok:
        from .steps import StepError
        raise StepError(reason)


def browser_scopes(ctx, phase):
    require(False, "Storage bindings require the isolated native profile")


def browser_fixture(ctx, action):
    if ctx.dry_run:
        return
    if action == "provider" and ctx.case_id == "TC-STORAGE-015":
        ctx.page.evaluate("window.dispatchEvent(new Event('taomni:qa-storage-provider'))")
        return
    require(ctx.case_id == "TC-STORAGE-017", "Browser-only storage fixture case required")
    if action == "connection":
        ctx.page.locator('[data-testid="storage-connect"]:enabled').click()
    else:
        require(action in ("offline", "online"), "Unknown storage fault")
        simulate(ctx, action)


def native_fixture(ctx, action):
    require(ctx.case_dir.name == "TC-STORAGE-017", "Wrong storage case")
    if action == "connection":
        require(ctx.session.execute(
            """return !!document.querySelector('[data-testid="storage-connection"]')?.value;"""
        ), "Missing native loopback connection")
    else:
        require(action in ("offline", "online"), "Invalid native storage fault")
        path = ctx.case_dir / "backup-service-mode.txt"
        require(path.is_file() and path.resolve().parent == ctx.case_dir.resolve(), "No local fixture")
        path.write_text("storage-offline" if action == "offline" else "normal", encoding="utf-8")
    return "Loopback storage fixture ready"


def read_status(ctx):
    # Project only binding references and counts inside the WebView. Never
    # transfer the connection list, proxy, credentials or local file paths.
    ctx.session.execute("""
      delete window.__qaStorageCounts;
      window.__TAURI_INTERNALS__.invoke('storage_status').then(s => {
        const ref = p => [p.id, p.connection, p.folder, p.managed, p.automatic,
            p.kind || p.protection, p.confirmed];
        const projects = [...s.datasets, ...s.spaces];
        window.__qaStorageCounts = {
          datasets: s.datasets.map(ref).sort(),
          spaces: s.spaces.map(ref).sort(),
          stores: s.stores.map(p => [p.id, p.generation, p.bound]),
          metrics: projects.map(p => s.health?.[p.id]?.metrics || {})
        };
      }, () => {window.__qaStorageCounts = {failed:true};});
    """)
    for _ in range(100):
        value = ctx.session.execute("return window.__qaStorageCounts || null")
        if value:
            ctx.session.execute("delete window.__qaStorageCounts")
            require(not value.get("failed"), "Could not read isolated storage status")
            return value
        time.sleep(.05)
    require(False, "Storage IPC unavailable")


def native_scopes(ctx, phase):
    require(ctx.case_dir.name == "TC-STORAGE-016", "Wrong scope observation case")
    observed = read_status(ctx)
    datasets, spaces, stores = (observed[key] for key in ("datasets", "spaces", "stores"))
    expected = {"baseline": 0, "restarted": 0, "first-space": 1, "second-space": 2, "reopened": 2}[phase]
    require({p[5] for p in datasets} == {"notes", "totp"} and len(datasets) == 2
            and all(not p[3] and p[6] for p in datasets), "Expected two independent approved datasets")
    require(len(spaces) == expected and len(stores) == int(bool(expected)), "Unexpected shared store count")
    require(len({p[0] for p in datasets + spaces}) == 2 + expected, "Reused a binding ID")
    require(len({p[1] for p in datasets + spaces}) == 1, "Project changed connections")
    require(all(p[5] == "encrypted" and p[3] == stores[0][0] and stores[0][2]
                for p in spaces), "Unexpected original or unbound file space")
    # A restart replaces the WebView but retains the case context.
    previous = getattr(ctx, "_storage_bindings", None)
    if phase != "baseline":
        require(previous is not None and previous["datasets"] == datasets
                and all(p in spaces for p in previous["spaces"])
                and (not previous["stores"] or previous["stores"] == stores), "Existing bindings changed")
    ctx._storage_bindings = observed
    with (ctx.case_dir / "storage-scopes.jsonl").open("a", encoding="utf-8") as out:
        out.write(json.dumps({"phase": phase, "stable": True, "independent": len(datasets),
                              "encrypted": len(spaces), "stores": len(stores)}) + "\n")
    return "Verified storage binding continuity"


# Compare geometry and rendered values inside the browser. Never return DOM
# strings, SVG paths, screenshot pixels, form values or live-region text.
START = r"""() => {
 const find = name => document.querySelector('[data-testid="storage-' + name + '"]');
 const indicator = find("indicator"), announce = find("announcement"), panel = find("panel");
 const details = find("details"), neighbor = announce?.nextElementSibling;
 if (!indicator || !panel || !details || !neighbor || !find("auto") || !find("files-auto")) return false;
 if (document.activeElement !== details) details.focus();
 const bounds = el => {
   const {x,y,width,height} = el.getBoundingClientRect();
   return [x,y,width,height];
 };
 if (indicator.getBoundingClientRect().width !== 24 || !neighbor.getBoundingClientRect().width) return false;
 const state = () => [
   JSON.stringify([bounds(indicator),bounds(neighbor)]),
   JSON.stringify([bounds(details),bounds(find("auto")),bounds(find("files-auto")),bounds(find("dataset-now"))]),
   [indicator.dataset.state, indicator.getAttribute("aria-label"), indicator.innerHTML].join("|"),
   panel.innerText
 ];
 const baseline = state(), start = performance.now();
 let prior = start, active = true;
 const stats = { frames:0, elapsedMs:0, longestGap:0, neighbor:0, actions:0, label:0,
                 panelText:0, live:0, focus:0, missing:0, hidden:0 };
 const observer = new MutationObserver(events => {
   for (const e of events) {
     const parent = e.target.nodeType === 1 ? e.target : e.target.parentElement;
     if (parent?.closest('[aria-live],[role="status"],[role="alert"]')) stats.live++;
   }
 });
 for (const el of [announce,panel]) observer.observe(el, {subtree:true,childList:true,characterData:true});
 const sample = () => {
   if (!active) return;
   const now = performance.now();
   stats.elapsedMs = now-start;
   stats.longestGap = Math.max(stats.longestGap,now-prior);
   prior = now;
   if (document.hidden) stats.hidden++;
   if (document.activeElement !== details) stats.focus++;
   if (!indicator.isConnected || !neighbor.isConnected || !details.isConnected) stats.missing++;
   try {
     const frame = state();
     ["neighbor","actions","label","panelText"].forEach((key,i) => {
       if (baseline[i] !== frame[i]) stats[key]++;
     });
   } catch { stats.missing++; }
   stats.frames++;
   requestAnimationFrame(sample);
 };
 window.__qaStopFrames = () => {
   active = false; observer.disconnect(); delete window.__qaStopFrames;
   return stats;
 };
 requestAnimationFrame(sample);
 return true;
}"""


def verify_frames(ctx, sample, duration):
    keys = {"frames", "elapsedMs", "longestGap", "neighbor", "actions", "label", "panelText",
            "live", "focus", "missing", "hidden", "getRequests", "passes", "requests",
            "retries", "headerWaitMs", "queuedMs", "elapsedPassMs"}
    require(sample.keys() <= keys and all(type(n) in (int, float)
            for value in sample.values() for n in (value if isinstance(value, list) else [value])),
            "Expected numeric counters only")
    (ctx.case_dir / "storage-quiet.json").write_text(json.dumps(sample, indent=2), encoding="utf-8")
    require(sample["elapsedMs"] >= duration * 1000 and sample["frames"] >= duration
            and sample["longestGap"] < 3000, "Incomplete frame sample")
    for key in ("neighbor", "actions", "label", "panelText", "live", "focus", "missing", "hidden"):
        require(sample[key] == 0, f"Unstable frame counter: {key}")


def simulate(ctx, state):
    ctx.page.evaluate("""state => window.dispatchEvent(
        new CustomEvent("taomni:qa-storage-check", {detail:state}))""", state)


def browser_quiet(ctx, args):
    if ctx.dry_run:
        return
    require(ctx.case_id == "TC-STORAGE-017", "Wrong storage case")
    page = ctx.page
    page.wait_for_timeout(500)
    require(page.evaluate(START), "Missing status controls")
    try:
        for duration in (100, 3400, 100):
            simulate(ctx, "probe")
            page.wait_for_timeout(duration)
            simulate(ctx, "online")
            page.wait_for_timeout(250)
    finally:
        sample = page.evaluate("window.__qaStopFrames()")
        verify_frames(ctx, sample, 4)
    for fault, state in (("conflict", "statusConflict"), ("auth", "statusAuth"), ("online", "statusReady")):
        simulate(ctx, fault)
        page.wait_for_selector(f'[data-testid="storage-indicator"][data-state="{state}"]', timeout=2000)
    simulate(ctx, "unknown")
    page.locator('[data-testid="storage-details"]').click()
    dialog = page.locator('[data-testid="storage-details-dialog"]')
    dialog.locator("progress:not([value])").wait_for(timeout=3000)
    simulate(ctx, "known")
    dialog.get_by_text("256 B / 512 B · 50%", exact=True).wait_for(timeout=3000)
    dialog.locator('[data-testid="storage-details-close"]').click()
    page.locator('[data-testid="storage-details"]').click()
    dialog.locator("progress[value='256'][max='512']").wait_for(timeout=3000)
    dialog.locator('[data-testid="storage-cancel"]').click()
    dialog.locator("progress").wait_for(state="detached", timeout=3000)
    dialog.locator('[data-testid="storage-details-close"]').click()


def settle_wkwebview_focus(ctx):
    # AppKit may scroll the Settings viewport on the frame after focus().
    # Complete the one intentional focus change before measuring any probe.
    # The subsequent 600s sample must still match a single fixed baseline.
    require(ctx.session.execute("""
      const button = document.querySelector('[data-testid="storage-details"]');
      if (!button) return false;
      button.focus();
      if (document.activeElement !== button) return false;
      const origin = button.getBoundingClientRect(), start = performance.now();
      let last = origin, stable = 0, frames = 0;
      window.__qaFocusSettle = null;
      const observe = () => {
        const rect = button.getBoundingClientRect(), elapsed = performance.now()-start;
        frames++;
        if (document.activeElement !== button || document.hidden || !button.isConnected ||
            !rect.width || !rect.height || elapsed > 2000) {
          window.__qaFocusSettle = false;
          return;
        }
        stable = ["x","y","width","height"].every(k => rect[k] === last[k]) ? stable+1 : 0;
        last = rect;
        if (stable >= 6 && elapsed >= 250) {
          window.__qaFocusSettle = [frames, elapsed, rect.x-origin.x, rect.y-origin.y];
        } else requestAnimationFrame(observe);
      };
      requestAnimationFrame(observe);
      return true;
    """), "Could not focus Settings details")
    for _ in range(45):
        time.sleep(.05)
        data = ctx.session.execute("return window.__qaFocusSettle")
        if data is None:
            continue
        require(isinstance(data, list) and len(data) == 4 and
                all(type(n) in (int, float) for n in data), "Unstable Settings focus")
        (ctx.case_dir / "storage-focus-settle.json").write_text(json.dumps(dict(
            frames=data[0], elapsedMs=data[1], dx=data[2], dy=data[3],
        )), encoding="utf-8")
        return
    require(False, "Settings focus did not settle")


def native_quiet(ctx, args):
    require(ctx.case_dir.name == "TC-STORAGE-017", "Wrong native storage case")
    events = ctx.case_dir / "backup-service-events.txt"
    time.sleep(1)
    if platform.system() == "Darwin":
        settle_wkwebview_focus(ctx)
    before = read_status(ctx)["metrics"]
    count = events.read_text(encoding="utf-8").count("storage_get")
    require(ctx.session.execute("return (" + START + ")()"), "Missing status controls")
    time.sleep(600.5)
    sample = ctx.session.execute("return window.__qaStopFrames()")
    after = read_status(ctx)["metrics"]
    sample["getRequests"] = events.read_text(encoding="utf-8").count("storage_get") - count
    require(len(before) == len(after) == 2, "Project count changed during observation")
    for key in ("passes", "requests", "retries", "headerWaitMs"):
        sample[key] = [b.get(key, 0) - a.get(key, 0) for a, b in zip(before, after)]
    sample["queuedMs"] = [b.get("queuedMs", 0) for b in after]
    sample["elapsedPassMs"] = [b.get("elapsedMs", 0) for b in after]
    verify_frames(ctx, sample, 600)
    require(len(sample["passes"]) == 2 and all(1 <= n <= 30 for n in sample["passes"]),
            "Expected two active idle schedules")
    require(sample["getRequests"] > 0 and all(n > 0 for n in sample["requests"]),
            "No verified loopback traffic")
    return "Stable status for two active idle schedules"
