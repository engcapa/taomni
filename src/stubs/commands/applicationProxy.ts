import { detectDetachedRoute } from "../../lib/detachedSession";
import {
  applicationEditorCommand, applicationProxyView, denyProxyEdit,
  planApplicationProxy, resetProxyEditors,
} from "./applicationProxyEditor";
import { readPreviewAppProxyStrict, writePreviewAppProxy } from "./applicationProxyStorage";
import { loadStubVault } from "./vault";

function readSettings() {
  try { return readPreviewAppProxyStrict(); }
  catch { return denyProxyEdit("proxy-config-read", true); }
}

/** Preview exposes only the application editor. A retired identity and its
 * review cannot authorize a write, or block editing the active profile. */
export function globalProxyPreview(cmd: string, args: Record<string, unknown>) {
  if (detectDetachedRoute() || /^#(?:screenshot-|html-preview=)/.test(location.hash)) {
    return denyProxyEdit("proxy-editor-owner");
  }
  const locked = loadStubVault().state === "locked";
  if (locked) resetProxyEditors();
  if (cmd === "get_app_proxy_config") return applicationProxyView(readSettings(), !locked);
  if (locked) return denyProxyEdit("proxy-editor-owner");
  const current = readSettings();
  if (cmd.startsWith("proxy_editor_")) return applicationEditorCommand(cmd, current, args);
  if (cmd !== "save_app_proxy_config") return denyProxyEdit("proxy-settings-command");
  const candidate = planApplicationProxy(current, args.config);
  if (JSON.stringify(current) !== JSON.stringify(candidate)) {
    try { writePreviewAppProxy(candidate); }
    catch { return denyProxyEdit("proxy-save-failed", true); }
  }
  return applicationProxyView(candidate, true);
}
