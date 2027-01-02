"""Leaf-module registrations; implementations never import the dispatch facade.

Keep feature extensions out of the oversized legacy native_steps owner. Existing
verb names, callables, state and cleanup stay with their original modules.
"""
from __future__ import annotations

from typing import Any, Callable

NativeVerb = Callable[[Any, Any], str]
RegisterVerb = Callable[[str], Callable[[NativeVerb], NativeVerb]]


def _file_absent_or_not_contains(ctx, args):
    """Native host-file negative assertions: absent path or missing marker text."""
    from .deadline import budget_time as time
    from pathlib import Path
    from .steps import StepError
    import json
    if not isinstance(args, dict) or "path" not in args:
        raise StepError("assert_file_absent/assert_file_not_contains: expected {path, ...}")
    path = Path(str(args["path"])).expanduser()
    timeout = float(args.get("timeout_sec", 5))
    deadline = time.monotonic() + timeout
    if args.get("_kind") == "absent":
        while True:
            if not path.exists():
                return f"disk verified absent: {path}"
            if time.monotonic() >= deadline:
                raise StepError(f"assert_file_absent failed: {path} exists")
            time.sleep(0.1)
    if "contains" not in args:
        raise StepError("assert_file_not_contains: expected {path, contains}")
    expected = str(args["contains"])
    state = "not read"
    while True:
        try:
            body = path.read_text(encoding="utf-8", errors="replace")
        except (FileNotFoundError, PermissionError) as exc:
            state = f"{type(exc).__name__}: {exc}"
        else:
            if expected not in body:
                return f"disk verified without {expected!r}: {path}"
            state = f"len={len(body)}"
        if time.monotonic() >= deadline:
            raise StepError(f"assert_file_not_contains failed: {path} ({state}) contains {expected!r}")
        time.sleep(0.2)


def _native_click_in_frame(ctx, args):
    """Click inside a cross-origin local-HTML frame at a fixture-known point."""
    from .steps import StepError
    import json
    if not isinstance(args, dict) or not all(isinstance(args.get(k), str) for k in ("frame", "selector")):
        raise StepError("click_in_frame: expected {frame, selector, point?}")
    import platform
    point = args.get("point")
    if platform.system() == "Darwin":
        point = args.get("macos_point", point)
    elif platform.system() == "Windows":
        point = args.get("windows_point", point)
    if not isinstance(point, dict) or "x" not in point or "y" not in point:
        raise StepError("click_in_frame: native requires a frame-relative point {x, y}")
    if platform.system() in ("Windows", "Darwin") and args["frame"] == '[data-testid="html-frame"]':
        # After a surface switch WebView2 can expose the previous frame bounds.
        # Check the target twice and dispatch just one viewport gesture. On
        # WKWebView the shared helper uses its existing OS pointer path.
        from .html_preview_observation import click_html_point
        return click_html_point(ctx, "native", args["selector"], point["x"], point["y"])

    rect = ctx.session.execute(
        "return (()=>{const el=document.querySelector(" + json.dumps(args["frame"]) + ");"
        "if(!el)return null;const r=el.getBoundingClientRect();"
        "return {x:r.x,y:r.y,width:r.width,height:r.height};})()"
    )
    if not isinstance(rect, dict) or rect.get("width", 0) <= 0:
        raise StepError("click_in_frame: frame element is not rendered")
    x, y = point["x"], point["y"]
    if x < 0 or y < 0 or x > rect["width"] or y > rect["height"]:
        raise StepError("click_in_frame: point lies outside the visible frame")
    from native_pointer import click_viewport_point
    click_viewport_point(ctx.session, round(rect["x"] + x), round(rect["y"] + y))
    return f"pointer click in frame at ({round(rect['x'] + x)},{round(rect['y'] + y)})"


def register(register_verb: RegisterVerb, verbs: dict[str, NativeVerb]) -> None:
    import platform
    from .native_app_menu import activate_app_menu

    @register_verb("activate_app_menu")
    def activate_menu(ctx, args):
        return activate_app_menu(ctx, args, verbs, appkit=platform.system() == "Darwin")

    from . import ui_control_assertions
    for name in ui_control_assertions.VERBS:
        register_verb(name)(ui_control_assertions.native(name))

    from .core_profile_observation import run as assert_core_profile_generation
    from .core_profile_observation import assert_headless_profile_blocked
    register_verb("assert_core_profile_generation")(assert_core_profile_generation)
    register_verb("assert_headless_profile_blocked")(assert_headless_profile_blocked)
    from .module_backup_observation import run as module_backup_probe
    register_verb("module_backup_probe")(module_backup_probe)
    from .module_live_backup_observation import run as module_live_backup_probe
    register_verb("module_live_backup_probe")(module_live_backup_probe)
    from .module_restore_observation import run as module_restore_probe
    register_verb("module_restore_probe")(module_restore_probe)
    from .restore_relaunch import run as native_confirm_restore_relaunch
    from .restore_relaunch import run_mfa as native_confirm_mfa_upgrade_relaunch
    register_verb("native_confirm_restore_relaunch")(native_confirm_restore_relaunch)
    register_verb("native_confirm_mfa_upgrade_relaunch")(native_confirm_mfa_upgrade_relaunch)
    @register_verb("assert_html_sftp_reads")
    def assert_html_sftp_reads(ctx, count):
        from .fixtures.isolated_html_sftp import assert_reads
        return assert_reads(ctx, count)

    from .html_asset_observation import observe as observe_local_html
    register_verb("assert_html_local_assets")(lambda ctx, args: observe_local_html(ctx, args, "native"))
    from .local_grant_observation import retired_options
    register_verb("assert_html_offline_policy")(retired_options)
    from .local_grant_observation import native as assert_cancelled_local_grant
    register_verb("assert_cancelled_local_grant")(assert_cancelled_local_grant)
    from .browser_core_only import observe as core_only, prepare_route
    register_verb("prepare_browser_core_route")(prepare_route)
    register_verb("assert_browser_core_only")(core_only)
    from .browser_cef_observation import run as assert_linux_cef_prototype
    register_verb("assert_linux_cef_prototype")(assert_linux_cef_prototype)
    from .fixtures.browser_cef_windows import run as assert_windows_cef_prototype
    register_verb("assert_windows_cef_prototype")(assert_windows_cef_prototype)
    from .fixtures.browser_windows_host import run as assert_windows_browser_host
    register_verb("assert_windows_browser_host")(assert_windows_browser_host)
    from .fixtures.browser_windows_workbench import run as assert_windows_workbench
    register_verb("assert_windows_workbench")(assert_windows_workbench)
    from .fixtures import browser_compat
    register_verb("assert_browser_compat")(browser_compat.observe)
    register_verb("browser_compat_action")(browser_compat.action)
    from .fixtures.browser_public import run as assert_browser_public
    register_verb("assert_browser_public")(assert_browser_public)
    from .fixtures.browser_public_h3 import run as assert_browser_public_h3
    register_verb("assert_browser_public_h3")(assert_browser_public_h3)
    from .fixtures.browser_windows_network import run as assert_windows_network
    register_verb("assert_windows_network")(assert_windows_network)
    from .fixtures.browser_cef_surface import run as assert_cef_surface
    register_verb("assert_cef_surface")(assert_cef_surface)
    from .browser_residue_observation import run as assert_browser_residue
    register_verb("assert_browser_residue")(assert_browser_residue)
    from .browser_upgrade_observation import run as assert_browser_profile_upgrade
    register_verb("assert_browser_profile_upgrade")(assert_browser_profile_upgrade)
    from .module_signed_observation import run as module_signed_probe
    register_verb("module_signed_probe")(module_signed_probe)
    from .module_execution_observation import run as module_execution_probe
    register_verb("module_execution_probe")(module_execution_probe)
    from .module_vnc_key_observation import run as assert_vnc_key_helper
    register_verb("assert_vnc_key_helper")(assert_vnc_key_helper)
    from .module_mail_observation import run as assert_signed_mail_host
    register_verb("assert_signed_mail_host")(assert_signed_mail_host)
    from .module_mfa_lifecycle_observation import run as assert_signed_mfa_lifecycle
    register_verb("assert_signed_mfa_lifecycle")(assert_signed_mfa_lifecycle)
    from .module_business_lifecycle_observation import run as assert_signed_module_lifecycle
    register_verb("assert_signed_module_lifecycle")(assert_signed_module_lifecycle)
    from .module_mfa_backup_observation import run as assert_signed_mfa_backup
    register_verb("assert_signed_mfa_backup")(assert_signed_mfa_backup)
    from .document_policy_observation import replace_review_copy, run as assert_document_policy_restore
    register_verb("assert_document_policy_restore")(assert_document_policy_restore)
    register_verb("replace_reviewed_backup")(replace_review_copy)
    from .module_sockscap_observation import run as assert_signed_sockscap_host, resource_fixture
    from .sockscap_redirector_observation import run as assert_signed_redirector_bridge
    register_verb("assert_signed_redirector_bridge")(assert_signed_redirector_bridge)
    from .fixtures.sockscap_redirector import check_archive
    register_verb("redirector_installer_fixture")(check_archive)
    from .module_sockscap_observation import show_section
    register_verb("assert_signed_sockscap_host")(assert_signed_sockscap_host)
    register_verb("sockscap_resource_fixture")(resource_fixture)
    from .sockscap_windows_observation import run as assert_signed_windows_capture
    register_verb("assert_signed_windows_capture")(assert_signed_windows_capture)
    register_verb("show_sockscap_section")(lambda ctx, args: show_section(ctx, args, mode="native"))
    from .module_screenshot_observation import run as assert_signed_screenshot_host
    register_verb("assert_signed_screenshot_host")(assert_signed_screenshot_host)
    from .module_vnc_server_observation import run as assert_signed_vnc_daemon
    register_verb("assert_signed_vnc_daemon")(assert_signed_vnc_daemon)
    from .module_rdp_server_observation import run as assert_signed_rdp_server
    register_verb("assert_signed_rdp_server")(assert_signed_rdp_server)
    from .servers_http_observation import run as assert_local_servers_http
    register_verb("assert_local_servers_http")(assert_local_servers_http)
    from .servers_ssh_observation import run as assert_local_servers_ssh
    register_verb("assert_local_servers_ssh")(assert_local_servers_ssh)
    from .module_servers_observation import run as assert_signed_servers_host
    register_verb("assert_signed_servers_host")(assert_signed_servers_host)
    from .rdp_helpers.signed_viewer_latency import run as assert_signed_rdp_latency
    register_verb("assert_signed_rdp_latency")(assert_signed_rdp_latency)
    from .module_download_observation import run as module_download_probe
    register_verb("module_download_probe")(module_download_probe)
    from .module_marketplace_observation import run as module_marketplace_probe
    register_verb("module_marketplace_probe")(module_marketplace_probe)
    from .module_upgrade_observation import run as module_upgrade_probe
    register_verb("module_upgrade_probe")(module_upgrade_probe)
    from .native_editor_probes import register as editor_probes
    from .terminal_rendering_probe import register_native as terminal_rendering
    from .mobile_native import register as mobile
    from .os_file_drag import native as os_file_drag
    from .workspace_drop_observation import native as assert_workspace_drop_import

    editor_probes(register_verb)
    terminal_rendering(verbs)
    mobile(register_verb, verbs["terminal_input"])
    register_verb("os_file_drag")(os_file_drag)
    register_verb("assert_workspace_drop_import")(assert_workspace_drop_import)
    from .file_clipboard import native as file_clipboard
    from .system_file_paste import run as system_file_paste
    register_verb("file_clipboard")(file_clipboard)
    register_verb("system_file_paste")(system_file_paste)
    from .explorer_observation import native as assert_explorer_files
    register_verb("assert_explorer_files")(assert_explorer_files)
    from .open_files_handoff import run as host_open_files_in_running_app
    register_verb("host_open_files_in_running_app")(host_open_files_in_running_app)
    from .file_open_observation import native as assert_file_open_bytes
    register_verb("assert_file_open_bytes")(assert_file_open_bytes)
    from .media_playback_observation import native as media_playback_trace
    register_verb("media_playback_trace")(media_playback_trace)
    from .file_dialog import run as native_file_dialog
    from .native_paste import copy as native_copy, run as native_paste
    from .export_quality import native as assert_export_quality
    register_verb("assert_export_quality")(assert_export_quality)
    from .office_package import native as assert_office_package
    register_verb("assert_office_package")(assert_office_package)
    from .illustrated_picture import native as assert_illustrated_picture
    register_verb("assert_illustrated_picture")(assert_illustrated_picture)
    from .ppt_list_preview import native as assert_ppt_list_preview
    register_verb("assert_ppt_list_preview")(assert_ppt_list_preview)
    from .drawio_roundtrip import assert_preview, assert_export
    register_verb("assert_drawio_preview")(assert_preview)
    register_verb("assert_drawio_roundtrip")(assert_export)
    from .control_wheel import native as control_wheel
    register_verb("control_wheel")(control_wheel)
    from .mouse_wheel import native as mouse_wheel
    register_verb("mouse_wheel")(mouse_wheel)
    from .markdown_export_observation import run as assert_markdown_artifact
    from .terminal_file_link import native as terminal_file_link
    from .html_preview_observation import native_click, native_observe
    from .craft_ribbon_layout import verify as assert_craft_ribbon_layout
    register_verb("assert_craft_ribbon_layout")(assert_craft_ribbon_layout)
    from .office_startup import observe as assert_office_startup
    register_verb("assert_office_startup")(assert_office_startup)
    from .craft_system_font import verify as check_font
    register_verb("assert_craft_system_font")(check_font)
    from .craft_language import menu_language
    register_verb("assert_craft_menu_language")(menu_language)
    from .craft_menu_input import edit as craft_edit, open_document as craft_open, ribbon_menu, save as craft_save
    register_verb("craft_save")(craft_save)
    register_verb("craft_edit")(craft_edit)
    register_verb("craft_ribbon_menu")(ribbon_menu)
    register_verb("craft_open_document")(craft_open)
    from . import craft_canvas_input
    register_verb("craft_canvas_point")(craft_canvas_input.point)
    register_verb("craft_canvas_paste")(craft_canvas_input.paste)
    register_verb("craft_canvas_keys")(craft_canvas_input.keys)
    from .craft_canvas_text import click as click_craft_canvas_text, verify as assert_craft_canvas_text
    register_verb("assert_craft_canvas_text")(assert_craft_canvas_text)
    register_verb("click_craft_canvas_text")(click_craft_canvas_text)
    from .office_frame_input import drawio_geometry, insert_pdf_page
    register_verb("drawio_geometry")(drawio_geometry)
    register_verb("pdfcraft_insert_page")(insert_pdf_page)
    from .visio_drawio_input import add_rectangle
    register_verb("drawio_add_rectangle")(add_rectangle)
    register_verb("native_file_dialog")(native_file_dialog)
    register_verb("native_paste")(native_paste)
    register_verb("native_copy")(native_copy)
    register_verb("assert_markdown_artifact")(assert_markdown_artifact)
    register_verb("terminal_file_link")(terminal_file_link)
    register_verb("html_preview_click")(native_click)
    from .html_origin_linux import run as review_linux_origin
    register_verb("native_linux_html_origin")(review_linux_origin)
    register_verb("assert_html_network")(native_observe)
    register_verb("assert_file_absent")(lambda ctx, args: _file_absent_or_not_contains(ctx, {**args, "_kind": "absent"}))
    register_verb("assert_file_not_contains")(lambda ctx, args: _file_absent_or_not_contains(ctx, {**args, "_kind": "not-contains"}))
    register_verb("click_in_frame")(_native_click_in_frame)
    from .linux_sandbox_readiness import run as assert_linux_browser_sandbox_launch
    register_verb("assert_linux_browser_sandbox_launch")(assert_linux_browser_sandbox_launch)
    from .sandbox_cancel import keep_blocked
    register_verb("native_keep_linux_sandbox_blocked")(keep_blocked)
    from .regular_store_observation import observe as regular_store
    from .slow_navigation_observation import check as held_navigation
    register_verb("assert_held_navigation")(lambda ctx, phase: held_navigation(ctx, phase, mode="native"))
    register_verb("assert_regular_store_continuity")(regular_store)
    from .html_system_observation import assert_handoff
    register_verb("assert_html_system_handoff")(lambda ctx, args: assert_handoff(ctx, args, mode="native"))
    from .browser_observations import native as assert_system_open
    from .browser_observations import native_download, save_path_native
    register_verb("assert_system_open")(assert_system_open)
    register_verb("save_download_path")(save_path_native)
    register_verb("assert_browser_download")(native_download)
    from .browser_probes import (
        assert_browser_requests_native,
        assert_site_events,
        assert_site_quiescent,
        assert_site_requests,
        browser_site_click_native,
        browser_site_type_native,
    )
    register_verb("assert_browser_requests")(assert_browser_requests_native)
    register_verb("assert_site_requests")(assert_site_requests)
    register_verb("assert_site_events")(assert_site_events)
    register_verb("assert_site_quiescent")(assert_site_quiescent)
    from .browser_leave import complete_route, confirm_leave
    from .browser_download_conflict import transfer_barrier
    register_verb("browser_download_barrier")(transfer_barrier)
    register_verb("assert_download_barrier")(transfer_barrier)
    register_verb("browser_confirm_generic_leave")(confirm_leave)
    register_verb("browser_complete_route")(complete_route)
    register_verb("browser_site_click")(browser_site_click_native)
    register_verb("browser_site_type")(browser_site_type_native)
    from .browser_tab_observations import native_assert as assert_browser_tabs, native_record as record_browser_tabs
    register_verb("record_browser_tabs")(record_browser_tabs)
    register_verb("assert_browser_tabs")(assert_browser_tabs)
    from .explorer_preview_visibility import native as show_explorer_preview
    register_verb("show_explorer_preview")(show_explorer_preview)
    from .viewer_raster import native as viewer_raster
    register_verb("viewer_raster")(viewer_raster)
    from .tao_provider_observation import observe as observe_tao_provider, assert_outcome
    register_verb("observe_tao_provider")(observe_tao_provider)
    register_verb("assert_tao_provider_outcome")(assert_outcome)
    from .tao_real_scenarios import run as tao_real_provider_scenarios
    register_verb("tao_real_provider_scenarios")(tao_real_provider_scenarios)
    from .tao_real_documents import run as tao_real_provider_documents
    register_verb("tao_real_provider_documents")(tao_real_provider_documents)
    from .tao_real_expanded import run as tao_real_provider_expanded
    register_verb("tao_real_provider_expanded")(tao_real_provider_expanded)
