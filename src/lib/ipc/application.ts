import { invoke } from "@tauri-apps/api/core";

export async function exitApp(): Promise<void> {
  return invoke("exit_app", {});
}

export async function listSystemFonts(): Promise<string[]> {
  return invoke<string[]>("list_system_fonts", {});
}

export function readSystemFont(family: string): Promise<ArrayBuffer> {
  return invoke<ArrayBuffer>("read_system_font", { family });
}
