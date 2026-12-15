import { MAX_OFFICE_BYTES } from "../taofficeLimits.ts";

// MessagePorts offered by detached frames deliver buffers from another realm.
// The built-in byteLength accessor checks the internal slot, even across windows.
const bufferLength = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength").get;

export function isCraftBuffer(value) {
  try {
    bufferLength.call(value);
    return true;
  } catch {
    return false;
  }
}

// Each save belongs to the document handle supplied by the host. A name from
// the sandbox can select Save As, but never supplies a native write path.
export function craftSaveTarget(source, editor, message, copyOnly = false) {
  if (source.readOnly || !source.saveCopy) throw new Error("This document is read-only.");
  if (!message.name?.toLowerCase().endsWith("." + editor.extension) || message.exported) {
    throw new Error("Choose the current document format to save.");
  }
  if (copyOnly || message.saveAs || message.name !== source.name || source.extension !== editor.extension || editor.extension === "pdf") {
    return "copy";
  }
  if (!source.saveOriginal) throw new Error("Original save is unavailable. Use Save As to keep your edits.");
  return "original";
}

export async function writeCraftSnapshot(source, snapshot) {
  const bytes = new Uint8Array(snapshot.bytes);
  if (snapshot.target === "copy") return source.saveCopy(bytes);
  const { revision, requestId } = snapshot;
  const receipt = await source.saveOriginal({ bytes, revision, requestId });
  if (receipt.requestId !== requestId || receipt.revision !== revision) {
    throw new Error("The host could not confirm this save.");
  }
  return source.name;
}

export async function writeCraftExport(source, { name, bytes }) {
  if (source.readOnly || !source.saveCopy || !source.copyExtensions?.includes("pdf") ||
    typeof name !== "string" || !/\.pdf$/i.test(name)) {
    throw new Error("PDF export is unavailable for this document.");
  }
  if (!isCraftBuffer(bytes) || bytes.byteLength < 5 || bytes.byteLength > MAX_OFFICE_BYTES ||
    new TextDecoder().decode(new Uint8Array(bytes, 0, 5)) !== "%PDF-") {
    throw new Error("The editor did not return a valid PDF.");
  }
  return source.saveCopy(new Uint8Array(bytes), { extension: "pdf" });
}
