"""Fixtures applied per testcase. Each one is `setup(ctx)` and optional `teardown(ctx)`.

Fixtures are referenced from a testcase's `fixtures: [...]` list. Builtin set:

* reset_db        - clears Taomni persistent state for this worker before the case
* ssh_required    - probe the configured ssh.host:port over TCP; skip case otherwise
* ssh_posix_required - explicitly configured POSIX SSH endpoint, without Win32 fallback
* sftp_required   - probe the configured sftp.host:port over TCP; skip case otherwise
* isolated_html_sftp - native loopback endpoint for a single in-memory report
* vnc_required    - reset the scriptable VNC fixture and expose a per-case event
                    log and command file as ${fixture.vnc_events} / ${fixture.vnc_control}
* ard_required    - macOS Screen Sharing with ARD login: ${fixture.ard_host} /
                    ${fixture.ard_port} / ${fixture.ard_user}, password in QA_ARD_PASSWORD
* jdtls_required  - JDK-on-PATH probe; skip case otherwise (never auto-fallback)
* java_test_bundle - resolve an installed java-test extension for native tests
* linux_x11_required - require the Linux X11/fcitx5 tools used by X11 gates
* workspace_root  - native-only: temp host dir seeded with files, exposed as
                    ${fixture.workspace_root}
* java_sample_projects - expose in-repo sample Maven/Gradle project roots as
                    ${fixture.maven_single_root} / ${fixture.gradle_single_root}
* java25_projects - create and compile isolated Maven + Gradle Java 25 projects
* git_diff_repo    - native-only reproducible Git history and worktree state
* editor_typing_fixtures - native-only deterministic 1 MiB / 5 MiB / small
                    Java-like plain-text fixtures for editor typing latency
* restore_24tab_fixtures - native-only deterministic 24-file workspace for
                    restore active-ready/all-ready timing measurement
* sortable_java_fixtures - native-only maven-single copy plus an unsorted
                    SortMembers.java for live source.sortMembers rearrange
* file_move_recovery_fixtures - native-only fresh folder with a simulated
                    Old.java -> New.java server-side move for recovery reversal
* java_rename_deleted_fixtures - native-only fresh folder staging the
                    deleted-after-rename (both-missing) and mixed restorable
                    journal shapes for rename-delete recovery
* view_state_fixtures - native-only 60-line Long.java for per-leaf caret,
                    scroll and fold restore across reload_window
* mail_server     - native: in-process fake IMAP/SMTP on 127.0.0.1 (seeded
                    INBOX); browser: stub server model. Exposes
                    ${fixture.mail_quick_connect}
* rdp_server_required - native-only: disposable RDP/vault credentials and a
                    free loopback port (QA_RDP_*), plus rdp-probe/Tk checks
* system_rdp_running - Windows-only: system Remote Desktop host enabled and
                    TermService running (QA_SYSTEM_RDP_PORT)
* release_build_required - native performance cases: the app under test is
                    a verified release QA build (CI capability `release`)
* rdp_baseline_required - Windows-only: TermService reference server with two
                    disposable accounts and in-session Tk targets (QA_RDP_BASELINE_*)
* rdp_audio_required - native: a default host audio output the RDP server can
                    loop back (Linux PipeWire null sink, Windows audio device;
                    macOS skips until output capture exists)

Custom fixtures live here, register in REGISTRY, and declare their name in
schema/testcase.schema.json. There is no runtime register() API.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Callable, Protocol

from . import mobile_web, mobile_service, mobile_openssh
from .. import servers_http_observation, servers_ssh_observation
from . import ard_required, editor_typing_fixtures, file_move_recovery_fixtures, git_diff_repo, java25_projects, java_rename_deleted_fixtures, java_sample_projects, java_test_bundle, jdtls_required, linux_desktop_required, linux_x11_required, mysql_required, reset_db, restore_24tab_fixtures, sftp_required, sortable_java_fixtures, ssh_required, view_state_fixtures, vnc_required, welcome_recents, workspace_root
from . import platform_workspace_root, explorer_global_search, explorer_index_probe
from . import sockscap_legacy, sockscap_redirector
from . import workspace_restore_sessions
from . import bookmark_assets
from . import clickhouse_required
from . import ssh_features_required
from . import compressed_upload
from . import ssh_posix_required
from . import session_config
from . import x11_session_required
from . import project_tree
from . import workspace_search_large
from . import workspace_explorer, workspace_hidden_entries, workspace_slow_lsp
from . import workspace_drop_import, workspace_file_clipboard, explorer_files, file_open_files
from .. import mobile_desktop_remote
from . import local_html_access
from . import markdown_native, file_open_entries, html_network_test, raster_files, browser_site, browser_system_proxy, browser_proxy_auth
from . import mailto_association, html_system_handoff
from . import workspace_html_lease, workspace_language_files, workspace_slow_sdk
from . import workspace_watch
from . import workspace_large_directory, workspace_home_documents
from . import workspace_home_git_documents
from . import workspace_execution_documents
from . import workspace_compact_tree
from . import workspace_ignored_ancestor_root
from . import parity005_completion
from . import parity006_replace
from . import parity008_git
from . import git_clone_source
from . import git_change_types
from . import parity009_ssr
from . import parity007_extract
from . import editor_save_race
from . import mail_storage, mail_stress
from . import mail_server
from . import macos_updater
from . import rdp_server_required
from . import system_rdp_running
from . import release_build_required
from . import rdp_baseline_required
from . import rdp_audio_required
from . import xrdp_server_required
from . import backup_policy
from . import calculator_rates
from . import core_profile_state
from . import model_inspector_gateway
from . import browser_limited_process
from . import browser_rejected_tls
from . import browser_cef_linux, browser_core_only, browser_module_grant, browser_residue, browser_upgrade
from . import browser_cef_windows
from . import browser_windows_host
from . import browser_windows_workbench
from . import browser_compat, browser_public
from . import browser_windows_network
from . import browser_cef_surface
from . import backup_cloud
from . import credential_store
from . import path_completion
from . import java_real_project
from . import dual_display_required
from . import rdp_deferred_clipboard
from . import module_offline_archive
from . import module_signed_archive, module_backup_data, module_voice, taoffice_media
from . import agent_owner_workbook
from . import module_preview
from . import module_upgrade
from . import module_legacy_install, module_legacy_mfa
from . import module_download
from . import module_download_preview
from . import module_marketplace, module_marketplace_preview
from . import module_execution
from . import tao_llm
from . import tao_custom_llm
from . import tao_messages
from . import tao_real_provider
from . import tao_agent
from . import tao_memory
from . import tao_history
from . import markdown_quality
from . import markdown_drawio, markdown_drawio_roundtrip, markdown_remote_images
from . import markdown_missing_assets
from . import markdown_testing


class FixtureContext(Protocol):
    page: object
    cfg: dict
    env: dict
    worker_id: int


@dataclass
class Fixture:
    name: str
    setup: Callable[..., None]
    teardown: Callable[..., None] | None = None


def _setup_html_sftp(ctx):
    from .isolated_html_sftp import setup
    setup(ctx)


def _teardown_html_sftp(ctx):
    from .isolated_html_sftp import teardown
    teardown(ctx)


REGISTRY: dict[str, Fixture] = {
    "module_preview": Fixture("module_preview", module_preview.setup),
    "module_vnc_preview": Fixture("module_vnc_preview", module_preview.setup_vnc),
    "module_rdp_preview": Fixture("module_rdp_preview", module_preview.setup_rdp),
    "module_mail_preview": Fixture("module_mail_preview", module_preview.setup_mail),
    "module_sockscap_preview": Fixture("module_sockscap_preview", module_preview.setup_sockscap),
    "sockscap_legacy_config": Fixture("sockscap_legacy_config", sockscap_legacy.setup),
    "sockscap_pending_recovery": Fixture("sockscap_pending_recovery", sockscap_legacy.setup_pending_recovery),
    "module_signed_sockscap_archive": Fixture("module_signed_sockscap_archive", sockscap_legacy.setup_signed, sockscap_redirector.teardown),
    "module_upgrade": Fixture("module_upgrade", module_upgrade.setup, module_upgrade.teardown),
    "module_legacy_install": Fixture("module_legacy_install", module_legacy_install.setup),
    "module_legacy_mfa": Fixture("module_legacy_mfa", module_legacy_mfa.setup),
    "module_download": Fixture("module_download", module_download.setup, module_download.teardown),
    "module_download_preview": Fixture("module_download_preview", module_download_preview.setup),
    "module_marketplace": Fixture("module_marketplace", module_marketplace.setup, module_marketplace.teardown),
    "module_legacy_roster": Fixture("module_legacy_roster", module_marketplace.setup_roster, module_marketplace.teardown),
    "module_marketplace_preview": Fixture("module_marketplace_preview", module_marketplace_preview.setup),
    "module_offline_archive": Fixture("module_offline_archive", module_offline_archive.setup),
    "module_backup_data": Fixture("module_backup_data", module_backup_data.setup, module_backup_data.teardown),
    "module_signed_archive": Fixture("module_signed_archive", module_signed_archive.setup),
    "taoffice_signed_media": Fixture("taoffice_signed_media", taoffice_media.setup),
    "taoffice_signed_pdf": Fixture("taoffice_signed_pdf", taoffice_media.setup_pdf),
    "taoffice_signed_excel": Fixture("taoffice_signed_excel", taoffice_media.setup_excel),
    "taoffice_signed_word": Fixture("taoffice_signed_word", taoffice_media.setup_word),
    "taoffice_signed_project": Fixture("taoffice_signed_project", taoffice_media.setup_project),
    "taoffice_signed_ppt": Fixture("taoffice_signed_ppt", taoffice_media.setup_ppt),
    "taoffice_signed_visio": Fixture("taoffice_signed_visio", taoffice_media.setup_visio),
    "taoffice_signed_image": Fixture("taoffice_signed_image", taoffice_media.setup_image),
    "calculator_signed": Fixture("calculator_signed", taoffice_media.setup_calculator),
    "calculator_rates_file": Fixture("calculator_rates_file", calculator_rates.setup, calculator_rates.teardown),
    "module_signed_mfa_archive": Fixture("module_signed_mfa_archive", module_signed_archive.setup_mfa),
    "module_signed_vnc_archive": Fixture("module_signed_vnc_archive", module_signed_archive.setup_vnc),
    "module_signed_rdp_archive": Fixture("module_signed_rdp_archive", module_signed_archive.setup_rdp),
    "module_signed_mail_archive": Fixture("module_signed_mail_archive", module_signed_archive.setup_mail),
    "module_signed_screenshot_archive": Fixture("module_signed_screenshot_archive", module_signed_archive.setup_screenshot),
    "module_signed_vnc_server_archive": Fixture("module_signed_vnc_server_archive", module_signed_archive.setup_vnc_server),
    "module_signed_rdp_server_archive": Fixture("module_signed_rdp_server_archive", module_signed_archive.setup_rdp_server),
    "module_signed_servers_archive": Fixture("module_signed_servers_archive", module_signed_archive.setup_servers),
    "agent_owner_workbook": Fixture("agent_owner_workbook", agent_owner_workbook.setup, agent_owner_workbook.teardown),
    "module_signed_voice_archive": Fixture("module_signed_voice_archive", module_voice.setup),
    "local_servers_http": Fixture("local_servers_http", servers_http_observation.setup),
    "local_servers_ssh": Fixture("local_servers_ssh", servers_ssh_observation.setup),
    "module_execution": Fixture("module_execution", module_execution.setup, module_execution.teardown),
    "markdown_testing": Fixture("markdown_testing", markdown_testing.setup, markdown_testing.teardown),
    "markdown_quality": Fixture("markdown_quality", markdown_quality.setup, markdown_quality.teardown),
    "markdown_drawio": Fixture("markdown_drawio", markdown_drawio.setup, markdown_drawio.teardown),
    "markdown_drawio_roundtrip": Fixture("markdown_drawio_roundtrip", markdown_drawio_roundtrip.setup),
    "markdown_remote_images": Fixture("markdown_remote_images", markdown_remote_images.setup, markdown_remote_images.teardown),
    "markdown_missing_assets": Fixture("markdown_missing_assets", markdown_missing_assets.setup, markdown_missing_assets.teardown),
    "tao_llm": Fixture("tao_llm", tao_llm.setup, tao_llm.teardown),
    "tao_custom_llm": Fixture("tao_custom_llm", tao_custom_llm.setup, tao_custom_llm.teardown),
    "tao_messages": Fixture("tao_messages", tao_messages.setup, tao_messages.teardown),
    "tao_real_provider": Fixture("tao_real_provider", tao_real_provider.setup, tao_real_provider.teardown),
    "tao_agent": Fixture("tao_agent", tao_agent.setup, tao_agent.teardown),
    "tao_memory": Fixture("tao_memory", tao_memory.setup),
    "tao_history": Fixture("tao_history", tao_history.setup),
    "mobile_web": Fixture("mobile_web", mobile_web.setup, mobile_web.teardown),
    "mobile_openssh": Fixture("mobile_openssh", mobile_openssh.setup, mobile_openssh.teardown),
    "mobile_service": Fixture("mobile_service", mobile_service.setup, mobile_service.teardown),
    "bookmark_assets": Fixture("bookmark_assets", bookmark_assets.setup),
    "mail_stress": Fixture("mail_stress", mail_stress.setup),
    "model_inspector_gateway": Fixture("model_inspector_gateway", model_inspector_gateway.setup, model_inspector_gateway.teardown),
    "dual_display_required": Fixture("dual_display_required", dual_display_required.setup),
    "path_completion": Fixture("path_completion", path_completion.setup),
    "backup_policy": Fixture("backup_policy", backup_policy.setup),
    "core_profile_state": Fixture("core_profile_state", core_profile_state.setup),
    "backup_cloud": Fixture("backup_cloud", backup_cloud.setup, backup_cloud.teardown),
    "credential_store": Fixture("credential_store", credential_store.setup),
    "project_tree": Fixture("project_tree", project_tree.setup),
    "reset_db":     Fixture("reset_db",     reset_db.setup,     reset_db.teardown),
    "ssh_required": Fixture("ssh_required", ssh_required.setup),
    "ssh_posix_required": Fixture("ssh_posix_required", ssh_posix_required.setup),
    "sftp_required": Fixture("sftp_required", sftp_required.setup),
    "compressed_upload": Fixture("compressed_upload", compressed_upload.setup, compressed_upload.teardown),
    "ssh_features_required": Fixture("ssh_features_required", ssh_features_required.setup),
    "unreachable_app_proxy": Fixture("unreachable_app_proxy", session_config.setup_unreachable_proxy, session_config.teardown_unreachable_proxy),
    "x11_session_required": Fixture("x11_session_required", x11_session_required.setup),
    "clickhouse_required": Fixture("clickhouse_required", clickhouse_required.setup),
    "mysql_required": Fixture("mysql_required", mysql_required.setup),
    "vnc_required": Fixture("vnc_required", vnc_required.setup),
    "ard_required": Fixture("ard_required", ard_required.setup, ard_required.teardown),
    "java_real_project": Fixture("java_real_project", java_real_project.setup),
    "jdtls_required": Fixture("jdtls_required", jdtls_required.setup),
    "java_test_bundle": Fixture("java_test_bundle", java_test_bundle.setup),
    "linux_x11_required": Fixture("linux_x11_required", linux_x11_required.setup),
    "linux_desktop_required": Fixture("linux_desktop_required", linux_desktop_required.setup),
    "workspace_root": Fixture("workspace_root", workspace_root.setup, workspace_root.teardown),
    "workspace_search_large": Fixture("workspace_search_large", workspace_search_large.setup),
    "workspace_explorer": Fixture("workspace_explorer", workspace_explorer.setup),
    "workspace_drop_import": Fixture("workspace_drop_import", workspace_drop_import.setup, workspace_drop_import.teardown),
    "workspace_file_clipboard": Fixture("workspace_file_clipboard", workspace_file_clipboard.setup, workspace_file_clipboard.teardown),
    "explorer_index_probe": Fixture("explorer_index_probe", explorer_index_probe.setup, platform_workspace_root.teardown),
    "explorer_global_search": Fixture("explorer_global_search", explorer_global_search.setup, platform_workspace_root.teardown),
    "explorer_upload": Fixture("explorer_upload", explorer_files.setup_upload, explorer_files.teardown),
    "explorer_files": Fixture("explorer_files", explorer_files.setup, explorer_files.teardown),
    "html_system_handoff": Fixture("html_system_handoff", html_system_handoff.setup, html_system_handoff.teardown),
    "explorer_open_files": Fixture("explorer_open_files", explorer_files.setup_open_files, explorer_files.teardown),
    "offline_local_html": Fixture("offline_local_html", local_html_access.setup_offline),
    "file_open_files": Fixture("file_open_files", file_open_files.setup, file_open_files.teardown),
    "isolated_html_sftp": Fixture("isolated_html_sftp", _setup_html_sftp, _teardown_html_sftp),
    "file_open_mail": Fixture("file_open_mail", file_open_files.setup_mail, mail_server.teardown),
    "markdown_native": Fixture("markdown_native", markdown_native.setup, markdown_native.teardown),
    "file_open_entries": Fixture("file_open_entries", file_open_entries.setup, file_open_entries.teardown),
    "html_network_test": Fixture("html_network_test", html_network_test.setup, html_network_test.teardown),
    "browser_limited_process": Fixture("browser_limited_process", browser_limited_process.setup, browser_limited_process.teardown),
    "browser_rejected_tls": Fixture("browser_rejected_tls", browser_rejected_tls.setup, browser_rejected_tls.teardown),
    "browser_cef_linux": Fixture("browser_cef_linux", browser_cef_linux.setup),
    "browser_cef_sdk": Fixture("browser_cef_sdk", browser_cef_linux.setup),
    "browser_cef_windows": Fixture("browser_cef_windows", browser_cef_windows.setup),
    "browser_cef_windows_ac": Fixture("browser_cef_windows_ac", browser_cef_windows.setup),
    "browser_cef_windows_engine": Fixture("browser_cef_windows_engine", browser_cef_windows.setup),
    "browser_windows_host": Fixture("browser_windows_host", browser_windows_host.setup),
    "browser_windows_workbench": Fixture("browser_windows_workbench", browser_windows_workbench.setup,
                                         browser_windows_workbench.teardown),
    "browser_draft_installation": Fixture("browser_draft_installation", module_preview.setup_browser_drafts),
    **browser_compat.fixtures(Fixture),
    "browser_public": Fixture("browser_public", browser_public.setup),
    "browser_windows_network": Fixture("browser_windows_network", browser_windows_network.setup,
                                       browser_windows_network.teardown),
    "browser_cef_surface": Fixture("browser_cef_surface", browser_cef_surface.setup),
    "browser_core_only": Fixture("browser_core_only", browser_core_only.setup),
    "browser_residue": Fixture("browser_residue", browser_residue.setup),
    "browser_v0613": Fixture("browser_v0613", browser_upgrade.setup),
    "browser_pre_v2": Fixture("browser_pre_v2", browser_upgrade.setup),
    "browser_module_grant": Fixture("browser_module_grant", browser_module_grant.setup, browser_module_grant.teardown),
    "mobile_browser_target": Fixture("mobile_browser_target", mobile_desktop_remote.setup_target, mobile_desktop_remote.teardown_target),
    "browser_site": Fixture("browser_site", browser_site.setup, browser_site.teardown),
    "mailto_association": Fixture("mailto_association", mailto_association.setup, mailto_association.teardown),
    "browser_proxy_auth": Fixture("browser_proxy_auth", browser_proxy_auth.setup, browser_proxy_auth.teardown),
    "browser_system_proxy": Fixture("browser_system_proxy", browser_system_proxy.setup, browser_system_proxy.teardown),
    "file_open_raster": Fixture("file_open_raster", raster_files.setup, raster_files.teardown),
    "taoffice_raster_edit": Fixture("taoffice_raster_edit", raster_files.setup_editor, raster_files.teardown),
    "explorer_large_directory": Fixture("explorer_large_directory", explorer_files.setup_large, explorer_files.teardown),
    "explorer_search_native": Fixture("explorer_search_native", explorer_files.setup_search_native, explorer_files.teardown),
    "workspace_compact_tree": Fixture("workspace_compact_tree", workspace_compact_tree.setup),
    "workspace_hidden_entries": Fixture("workspace_hidden_entries", workspace_hidden_entries.setup),
    "workspace_slow_lsp": Fixture("workspace_slow_lsp", workspace_slow_lsp.setup),
    "workspace_html_lease": Fixture("workspace_html_lease", workspace_html_lease.setup, workspace_html_lease.teardown),
    "workspace_language_files": Fixture("workspace_language_files", workspace_language_files.setup),
    "workspace_watch": Fixture("workspace_watch", workspace_watch.setup),
    "workspace_large_directory": Fixture("workspace_large_directory", workspace_large_directory.setup),
    "workspace_home_documents": Fixture("workspace_home_documents", workspace_home_documents.setup, workspace_home_documents.teardown),
    "workspace_home_git_documents": Fixture("workspace_home_git_documents", workspace_home_git_documents.setup, workspace_home_documents.teardown),
    "workspace_execution_documents": Fixture("workspace_execution_documents", workspace_execution_documents.setup, platform_workspace_root.teardown),
    "workspace_slow_sdk": Fixture("workspace_slow_sdk", workspace_slow_sdk.setup, workspace_slow_sdk.teardown),
    "platform_workspace_root": Fixture("platform_workspace_root", platform_workspace_root.setup, platform_workspace_root.teardown),
    "workspace_ignored_ancestor_root": Fixture("workspace_ignored_ancestor_root", workspace_ignored_ancestor_root.setup),
    "workspace_restore_sessions": Fixture("workspace_restore_sessions", workspace_restore_sessions.setup, workspace_restore_sessions.teardown),
    "java_sample_projects": Fixture("java_sample_projects", java_sample_projects.setup),
    "java25_projects": Fixture("java25_projects", java25_projects.setup),
    "git_diff_repo": Fixture("git_diff_repo", git_diff_repo.setup, git_diff_repo.teardown),
    "git_clone_source": Fixture("git_clone_source", git_clone_source.setup, git_clone_source.teardown),
    "welcome_recents": Fixture("welcome_recents", welcome_recents.setup, welcome_recents.teardown),
    "editor_typing_fixtures": Fixture("editor_typing_fixtures", editor_typing_fixtures.setup, editor_typing_fixtures.teardown),
    "restore_24tab_fixtures": Fixture("restore_24tab_fixtures", restore_24tab_fixtures.setup, restore_24tab_fixtures.teardown),
    "sortable_java_fixtures": Fixture("sortable_java_fixtures", sortable_java_fixtures.setup),
    "file_move_recovery_fixtures": Fixture("file_move_recovery_fixtures", file_move_recovery_fixtures.setup),
    "java_rename_deleted_fixtures": Fixture("java_rename_deleted_fixtures", java_rename_deleted_fixtures.setup),
    "view_state_fixtures": Fixture("view_state_fixtures", view_state_fixtures.setup),
    "editor_save_race": Fixture("editor_save_race", editor_save_race.setup, editor_save_race.teardown),
    "parity005_completion": Fixture("parity005_completion", parity005_completion.setup, parity005_completion.teardown),
    "parity006_replace": Fixture("parity006_replace", parity006_replace.setup, parity006_replace.teardown),
    "parity008_git": Fixture("parity008_git", parity008_git.setup, parity008_git.teardown),
    "git_change_types": Fixture("git_change_types", git_change_types.setup, git_change_types.teardown),
    "parity009_ssr": Fixture("parity009_ssr", parity009_ssr.setup, parity009_ssr.teardown),
    "parity007_extract": Fixture("parity007_extract", parity007_extract.setup, parity007_extract.teardown),
    "mail_storage": Fixture("mail_storage", mail_storage.setup),
    "mail_archive_batches": Fixture("mail_archive_batches", mail_storage.setup_batched),
    "mail_archive_manager": Fixture("mail_archive_manager", mail_storage.setup_manager),
    "mail_server": Fixture("mail_server", mail_server.setup, mail_server.teardown),
    "macos_updater": Fixture("macos_updater", macos_updater.setup, macos_updater.teardown),
    "rdp_server_required": Fixture("rdp_server_required", rdp_server_required.setup),
    "rdp_deferred_clipboard": Fixture("rdp_deferred_clipboard", rdp_deferred_clipboard.setup, rdp_deferred_clipboard.teardown),
    "system_rdp_running": Fixture("system_rdp_running", system_rdp_running.setup),
    "release_build_required": Fixture("release_build_required", release_build_required.setup),
    "rdp_baseline_required": Fixture("rdp_baseline_required", rdp_baseline_required.setup, rdp_baseline_required.teardown),
    "rdp_audio_required": Fixture("rdp_audio_required", rdp_audio_required.setup, rdp_audio_required.teardown),
    "xrdp_server_required": Fixture("xrdp_server_required", xrdp_server_required.setup, xrdp_server_required.teardown),
}


class FixtureSkip(Exception):
    """Fixture decided this case is not runnable in the current environment."""


def get(name: str) -> Fixture:
    if name not in REGISTRY:
        raise KeyError(f"unknown fixture: {name}. Known: {sorted(REGISTRY)}")
    return REGISTRY[name]
