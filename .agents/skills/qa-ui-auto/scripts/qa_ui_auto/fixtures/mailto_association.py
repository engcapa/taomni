"""Size-only observation of the fixed Windows mailto association for TC-BROWSER-062.

This never supplies a return-string buffer, sets a default app, launches a
handler, uses test input as a scheme or treats absence/unknown as a passing UI.
"""
from __future__ import annotations

import ctypes
import json
import platform

ASSOCF_NOFIXUPS = 0x0100
ASSOCF_INIT_IGNOREUNKNOWN = 0x0400
ASSOCF_IS_PROTOCOL = 0x1000
ASSOCSTR_FRIENDLYAPPNAME = 4
ASSOCSTR_PROGID = 20
S_FALSE = 1
NO_ASSOCIATION = 0x80070483  # HRESULT_FROM_WIN32(ERROR_NO_ASSOCIATION)


def _read_size(query, kind):
    count = ctypes.c_uint32()
    hr = query(ASSOCF_IS_PROTOCOL | ASSOCF_NOFIXUPS | ASSOCF_INIT_IGNOREUNKNOWN,
               kind, "mailto", None, None, ctypes.byref(count)) & 0xffffffff
    if hr == S_FALSE and count.value > 1:
        return "available"
    if hr == NO_ASSOCIATION:
        return "noAssociationReported"
    return "unknown"


def observe(query):
    return {"schema": "qa.windows-mailto-association.v1",
            "defaultProgramId": _read_size(query, ASSOCSTR_PROGID),
            "displayName": _read_size(query, ASSOCSTR_FRIENDLYAPPNAME)}


def setup(ctx):
    if (ctx.case_id != "TC-BROWSER-062" or ctx.cfg["app"]["mode"] != "native"
            or platform.system() != "Windows"):
        raise ValueError("mailto association observation requires the registered Windows native case")
    try:
        # LOAD_LIBRARY_SEARCH_SYSTEM32; only the documented size is returned.
        lib = ctypes.WinDLL("shlwapi.dll", winmode=0x800)
        query = lib.AssocQueryStringW
        query.restype = ctypes.c_int32
        query.argtypes = (ctypes.c_uint32, ctypes.c_int32, ctypes.c_wchar_p,
                          ctypes.c_wchar_p, ctypes.c_void_p, ctypes.POINTER(ctypes.c_uint32))
        receipt = observe(query)
    except (OSError, AttributeError):
        # A missing API cannot absolve the original gesture or its assertions.
        receipt = {"schema": "qa.windows-mailto-association.v1",
                   "defaultProgramId": "unknown", "displayName": "unknown"}
    (ctx.case_dir / "windows-mailto-association.json").write_text(
        json.dumps(receipt, indent=2) + "\n", encoding="utf-8")


def teardown(ctx):
    pass  # No association, process or machine setting has been changed.
