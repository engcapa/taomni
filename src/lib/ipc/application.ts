import { invoke } from "@tauri-apps/api/core";

import { browserExitOperationId } from "../openFile/exitDecisions";

export async function exitApp(): Promise<void> {
  const operationId = browserExitOperationId();
  return invoke("exit_app", operationId ? { operationId } : {});
}

export async function listSystemFonts(): Promise<string[]> {
  return invoke<string[]>("list_system_fonts", {});
}

export type DocumentFontStyle = "regular" | "bold" | "italic" | "boldItalic";

export type MacEditAction = "undo" | "redo" | "selectAll";

export function macosPerformEditAction(action: MacEditAction): Promise<void> {
  return invoke("macos_perform_edit_action", { action });
}

export function readSystemFont(family: string, style: DocumentFontStyle = "regular"): Promise<ArrayBuffer> {
  return invoke<ArrayBuffer>("read_system_font", { family, style });
}
