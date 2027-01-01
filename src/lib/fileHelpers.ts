import {
  selectSaveFilePath,
  writeStreamAbort,
  writeStreamAppend,
  writeStreamClose,
  writeStreamOpen,
} from "./ipc";
import { getAppPlatform, isTauriRuntime } from "./runtime";

/**
 * File open/save helpers for session import/export and similar flows.
 *
 * Open helpers use the webview's built-in HTML `<input type="file">` chooser.
 * Download helpers use Tauri's native save dialog in the desktop app and a Blob
 * download in the browser dev server. The webview owns and parents those dialogs to the app window, so
 * they stay attached and never sink behind it on focus loss (unlike a spawned
 * `zenity`/`kdialog` process, whose file-selection window cannot be reliably
 * parented).
 *
 * On Linux the WebKitGTK chooser builds its filter from MIME types only and
 * silently drops extensions that have no MIME mapping (e.g. ZeroOmega `.bak`,
 * WindTerm `.sessions`, Xshell `.xsh`/`.xts`) with no "All files" escape hatch.
 * So we skip the `accept` filter on Linux and show every file; the importers
 * validate by content rather than by suffix. macOS/Windows handle the `accept`
 * list correctly (and offer an "All files" option), so we keep it there.
 */

function applyAccept(input: HTMLInputElement, accept: string): void {
  if (getAppPlatform() !== "linux") {
    input.accept = accept;
  }
}

// WebKitGTK may collect a detached input while its native chooser is still
// open. Keep it in the requesting document until a decision or page teardown.
// A focus change alone does not mean the user cancelled.
function chooseFile(accept: string): Promise<File | null> {
  return new Promise((resolve, reject) => {
    const input = document.createElement("input");
    input.type = "file";
    input.hidden = true;
    applyAccept(input, accept);
    function cleanup() {
      input.removeEventListener("change", selected);
      input.removeEventListener("cancel", cancelled);
      window.removeEventListener("pagehide", cancelled);
      input.remove();
    }
    function selected() {
      const file = input.files?.[0] ?? null;
      cleanup();
      resolve(file);
    }
    function cancelled() {
      cleanup();
      resolve(null);
    }
    input.addEventListener("change", selected);
    input.addEventListener("cancel", cancelled);
    window.addEventListener("pagehide", cancelled);
    try {
      document.body.append(input);
      input.click();
    } catch (error) {
      cleanup();
      reject(error);
    }
  });
}

export async function openTextFile(accept: string): Promise<string | null> {
  const file = await chooseFile(accept);
  return file ? file.text() : null;
}

export interface OpenedTextFile {
  name: string;
  text: string;
}

export async function openTextFileWithName(accept: string): Promise<OpenedTextFile | null> {
  const file = await chooseFile(accept);
  return file ? { name: file.name, text: await file.text() } : null;
}

export async function openBinaryFile(accept: string): Promise<ArrayBuffer | null> {
  const file = await chooseFile(accept);
  return file ? file.arrayBuffer() : null;
}

export async function downloadTextFile(filename: string, text: string, type: string): Promise<string | null> {
  if (isTauriRuntime()) {
    const path = await selectSaveFilePath(filename);
    if (!path) return null;
    await writeTextToPath(path, text);
    return path;
  }

  const blob = new Blob([text], { type });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.style.display = "none";
  document.body.appendChild(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 0);
  return filename;
}

async function writeTextToPath(path: string, text: string): Promise<void> {
  const bytes = new TextEncoder().encode(text);
  let handleId: string | null = null;
  try {
    handleId = await writeStreamOpen(path);
    const chunkSize = 256 * 1024;
    for (let offset = 0; offset < bytes.byteLength; offset += chunkSize) {
      const end = Math.min(offset + chunkSize, bytes.byteLength);
      await writeStreamAppend(handleId, bytes.subarray(offset, end));
    }
    await writeStreamClose(handleId);
  } catch (err) {
    if (handleId) await writeStreamAbort(handleId).catch(() => undefined);
    throw err;
  }
}
