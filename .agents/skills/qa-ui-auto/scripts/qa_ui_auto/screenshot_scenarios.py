"""Isolated native screenshot scenarios; never a raw-JS testcase escape hatch.

Promises are settled in a slot then observed synchronously. WKWebView's QA
bridge does not serialize pending Promises returned by execute/sync.
"""
from __future__ import annotations

import json
import uuid
from .deadline import CaseTimeout, budget_time as time
from .steps import StepError

SCENARIOS = {
    "displays": "screenshot_qa_displays",
    "capture": "screenshot_qa_capture",
    "capture-fidelity": "screenshot_qa_capture_fidelity",
    "ocr-redact": "screenshot_qa_ocr_redact",
    "ocr-disabled": "screenshot_qa_ocr_redact",
    "ocr-offline-module": "screenshot_qa_ocr_redact",
    "ocr-private-module": "screenshot_qa_ocr_redact",
    "scroll": "screenshot_qa_scroll",
    "overlay-copy": "screenshot_qa_overlay_copy",
    "record": "screenshot_qa_record",
    "recorder": "screenshot_qa_recorder",
    "recorder-cancel": "screenshot_qa_recorder",
    "pin": "screenshot_qa_pin",
    "pin-tools": "screenshot_qa_pin_tools",
    "pin-arrangement": "screenshot_qa_pin_arrangement",
    "scroll-manual": "screenshot_qa_scroll_manual",
    "scroll-horizontal": "screenshot_qa_scroll_manual",
    "scroll-exit": "screenshot_qa_scroll_exit",
    "colors": "screenshot_qa_colors",
    "annotation-tools": "screenshot_qa_annotation_tools",
    "freehand": "screenshot_qa_freehand",
    "hotkey": "screenshot_qa_hotkey",
    "controls": "screenshot_qa_controls",
    "current-window": "screenshot_qa_current_window",
    "full-recorder": "screenshot_qa_full_recorder",
    "macos-capture-source": "screenshot_qa_macos_capture_source",
    "scroll-permission-error": "screenshot_qa_scroll_permission_error",
    "capture-permission-error": "screenshot_qa_capture_permission_error",
    "escape-entry": "screenshot_qa_escape_entry",
    "startup-timing": "screenshot_qa_startup_timing",
    "startup-isolation": "screenshot_qa_startup_isolation",
    "startup-flash": "screenshot_qa_startup_flash",
    "clipboard-retry": "screenshot_qa_clipboard_retry",
    "resident-overlay": "screenshot_qa_resident_overlay",
    "x11-compositor-bypass": "screenshot_qa_x11_compositor_bypass",
}

# Seconds the runner waits for one scenario result. Startup measurement opens
# the overlay in three groups of 20 real captures. The case's own deadline
# remains authoritative through budget_time; this cap must not undercut it.
DEFAULT_DEADLINE = 90
DEADLINES = {"startup-timing": 600, "startup-isolation": 150, "ocr-offline-module": 120,
             "ocr-private-module": 250}


def private_receipt(state):
    """Retain fixed checks only. Never echo private reply data to artifacts."""
    failure = {"done": True, "error": "missing or unexpected private OCR evidence"}
    if not isinstance(state, dict) or set(state) != {"done", "value"} or state["done"] is not True:
        return failure
    value = state["value"]
    if not isinstance(value, str) or not value.startswith("OK ") or len(value) > 1024:
        return failure

    def unique(pairs):
        result = dict(pairs)
        if len(result) != len(pairs):
            raise ValueError("duplicate field")
        return result

    try:
        info = json.loads(value[3:], object_pairs_hook=unique)
    except (ValueError, RecursionError):
        return failure
    checks = {"recognized", "bound", "oneRelease", "private"}
    if (not isinstance(info, dict) or set(info) != checks | {"version", "region"}
            or info["version"] != "0.1.6" or any(info[k] is not True for k in checks)):
        return failure
    region = info["region"]
    if (not isinstance(region, dict) or set(region) != checks | {"separate", "revoked"}
            or any(v is not True for v in region.values())):
        return failure
    return {"done": True, "value": "OK " + json.dumps(info, sort_keys=True)}


def run_scenario(ctx, args):
    if not isinstance(args, dict) or set(args) - {"scenario", "format", "secs", "signed_renderer"}:
        raise StepError("native_screenshot_scenario: unexpected arguments")
    scenario = args.get("scenario")
    if scenario not in SCENARIOS:
        raise StepError(f"native_screenshot_scenario: unknown scenario {scenario!r}")
    params = {}
    if scenario == "scroll-horizontal":
        params["horizontal"] = True
    if scenario == "ocr-disabled":
        params["expectDisabled"] = True
    if scenario == "ocr-offline-module":
        params["expectOffline"] = True
    if scenario == "ocr-private-module":
        params["expectPrivate"] = True
    recorder = scenario in {"recorder", "recorder-cancel"}
    if scenario == "recorder-cancel":
        params["expectCancel"] = True
    if "signed_renderer" in args:
        if args["signed_renderer"] is not True or not recorder:
            raise StepError("native_screenshot_scenario: signed_renderer requires a recorder scenario")
        params["expectSignedRenderer"] = True
    if recorder or scenario in {"record", "macos-capture-source"}:
        if args.get("format") not in {"gif", "mp4"}:
            raise StepError(f"native_screenshot_scenario: {scenario} requires format gif or mp4")
        params["format"] = args["format"]
    elif "format" in args:
        raise StepError(f"native_screenshot_scenario: {scenario} does not accept format")
    if scenario == "record":
        secs = args.get("secs", 3)
        if isinstance(secs, bool) or not isinstance(secs, int) or not 1 <= secs <= 8:
            raise StepError("native_screenshot_scenario: secs must be an integer in 1..8")
        params["secs"] = secs
    elif "secs" in args:
        raise StepError("native_screenshot_scenario: secs only applies to record")

    slot = "__qaScreenshot_" + uuid.uuid4().hex
    key = json.dumps(slot)
    command = json.dumps(SCENARIOS[scenario])
    result = None
    transport_error = None
    path = ctx.case_dir / f"screenshot-{scenario}-{params.get('format', 'png')}-{slot[-8:]}.json"
    try:
        started = ctx.session.execute(
            f"window[{key}] = {{done:false}}; "
            f"window.__TAURI_INTERNALS__.invoke({command}, {json.dumps(params)}).then("
            f"value => window[{key}] = {{done:true,value}}, "
            f"error => window[{key}] = {{done:true,error:String(error)}}); return true;"
        )
        if started is not True:
            raise StepError("native_screenshot_scenario: could not start isolated QA command")
        deadline = time.monotonic() + DEADLINES.get(scenario, DEFAULT_DEADLINE)
        while time.monotonic() < deadline:
            state = ctx.session.execute(f"return window[{key}] || null;")
            if isinstance(state, dict) and state.get("done"):
                result = private_receipt(state) if scenario == "ocr-private-module" else state
                break
            time.sleep(0.2)
    except CaseTimeout as error:
        transport_error = "private review timed out" if scenario == "ocr-private-module" else str(error)
        raise
    except Exception as error:
        if scenario == "ocr-private-module":
            transport_error = "private review transport failed"
            raise StepError(f"native_screenshot_scenario: {transport_error}; see {path.name}") from None
        transport_error = str(error)
        raise StepError(f"native_screenshot_scenario: {error}; see {path.name}") from error
    finally:
        try:
            ctx.session.execute(f"delete window[{key}]; return true;")
        except Exception:
            pass
        path.write_text(json.dumps({"scenario": scenario, "params": params, "result": result,
                                    "transportError": transport_error},
                                   indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    if result is None:
        raise StepError(f"native_screenshot_scenario: {scenario} timed out; see {path.name}")
    if "error" in result:
        raise StepError(f"native_screenshot_scenario: {result['error']}")
    value = result.get("value")
    if not isinstance(value, str) or not value.startswith("OK "):
        raise StepError(f"native_screenshot_scenario: {value!r}; see {path.name}")
    try:
        details = json.loads(value[3:])
    except (TypeError, ValueError) as e:
        raise StepError(f"native_screenshot_scenario: invalid evidence: {e}") from e
    if not isinstance(details, dict) or not details:
        raise StepError("native_screenshot_scenario: missing evidence details")
    if scenario == "ocr-private-module":
        if (details.get("version") != "0.1.6" or
                any(details.get(k) is not True for k in ("recognized", "bound", "oneRelease", "private"))):
            raise StepError("native_screenshot_scenario: missing private OCR evidence")
    return f"native {scenario} verified: {path.name}; {value}"
