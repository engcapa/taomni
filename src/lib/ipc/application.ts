import { invoke } from "@tauri-apps/api/core";

export async function exitApp(): Promise<void> {
  return invoke("exit_app", {});
}

export async function listSystemFonts(): Promise<string[]> {
  return invoke<string[]>("list_system_fonts", {});
}

export type DocumentFontStyle = "regular" | "bold" | "italic" | "boldItalic";

export function readSystemFont(family: string, style: DocumentFontStyle = "regular"): Promise<ArrayBuffer> {
  return invoke<ArrayBuffer>("read_system_font", { family, style });
}
