import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "../runtime";
import { officeOpenBytes } from "./preferences";
import { DOCUMENT_SAVE_LIMIT, unpackDocument } from "./documentEdit";
import { type ViewerBytes } from "../viewer";

type CopyExtension = "mp4" | "webm" | "svg" | "pdf" | "xlsx" | "mpp" | "drawio" | "vsdx" | "png" | "jpg";
export interface ModuleSaveCopyOptions { extension?: CopyExtension; pdfExportName?: string }

const copyExtensions: Readonly<Record<string, readonly CopyExtension[]>> = Object.freeze({
  "taoffice-word": Object.freeze(["pdf"] as const),
  "taoffice-excel": Object.freeze(["pdf"] as const),
  "taoffice-ppt": Object.freeze(["pdf"] as const),
  "taoffice-video": Object.freeze(["mp4", "webm"] as const),
  "taoffice-visio": Object.freeze(["svg", "pdf", "drawio", "vsdx"] as const),
  "taoffice-project": Object.freeze(["xlsx", "mpp"] as const),
  "taoffice-image": Object.freeze(["png", "jpg"] as const),
});

export function moduleCopyExtensions(slug: string): readonly CopyExtension[] | undefined {
  return Object.hasOwn(copyExtensions, slug) ? copyExtensions[slug] : undefined;
}

export interface MediaSourceLease { url: string; close: () => void }

export async function readModuleDocument(path: string, slug: string, version: string, maxBytes = officeOpenBytes()): Promise<Blob> {
  if (!isTauriRuntime()) {
    const { readPreviewDocument } = await import("../../stubs/documentEdit");
    return readPreviewDocument(path, maxBytes);
  }
  const response = await invoke<ArrayBuffer>("viewer_document_read_binary", { path, slug, version, maxBytes });
  const { info: mime, bytes } = unpackDocument<string>(response);
  return new Blob([bytes], { type: mime });
}

export async function selectModuleDocumentPicture(path: string, version: string): Promise<File | null> {
  const selected = await invoke<(ViewerBytes & { name: string }) | null>("viewer_document_select_picture", { path, version });
  return selected ? new File([Uint8Array.from(selected.bytes)], selected.name, { type: selected.mime }) : null;
}

export async function selectModuleProjectWorkbook(path: string, version: string, maxBytes = officeOpenBytes()): Promise<File | null> {
  const result = await invoke<ArrayBuffer>("viewer_document_select_project_workbook", { path, version, maxBytes, binary: true });
  if (!result.byteLength) return null;
  const { info, bytes } = unpackDocument<{ name: string; mime: string }>(result);
  return new File([bytes], info.name, { type: info.mime });
}

const WINDOWS_RESERVED_STEM_RE = /^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])$/i;

export function isValidPdfExportName(exportName: unknown, sourceName: string): exportName is string {
  if (typeof exportName !== "string") return false;
  if (!exportName || exportName.length > 200) return false;
  if (exportName === "." || exportName === "..") return false;
  if (/[/\\:\x00-\x1f\x7f]/.test(exportName)) return false;
  if (/[ .]$/.test(exportName) || /^\s/.test(exportName)) return false;
  if (!/\.pdf$/i.test(exportName)) return false;
  const stem = exportName.slice(0, -4);
  if (!stem || !stem.trim()) return false;
  const firstSegment = stem.split(".")[0];
  if (WINDOWS_RESERVED_STEM_RE.test(firstSegment)) return false;
  if (exportName.toLowerCase() === sourceName.toLowerCase()) return false;
  return true;
}

export function saveModuleDocumentCopy(
  path: string, name: string, slug: string, version: string, bytes: Uint8Array, options?: ModuleSaveCopyOptions,
): Promise<string | null> {
  if (!bytes.length || bytes.length > DOCUMENT_SAVE_LIMIT) {
    return Promise.reject(new Error("Document copies are limited to 512 MiB."));
  }
  const outputExtension = options?.extension;
  const exportName = options?.pdfExportName;
  if (exportName !== undefined && (slug !== "taoffice-pdf" || outputExtension !== undefined ||
      !isValidPdfExportName(exportName, name))) {
    return Promise.reject(new Error("Invalid PDF export name."));
  }
  if (outputExtension !== undefined && (!moduleCopyExtensions(slug)?.includes(outputExtension)
    || (slug === "taoffice-visio" && outputExtension === "vsdx" && !/\.drawio$/i.test(name)))) {
    return Promise.reject(new Error("The requested document copy format is unavailable."));
  }
  if (isTauriRuntime()) {
    const metadata = encodeURIComponent(
      JSON.stringify({ path, slug, version, outputExtension, pdfExportName: exportName }),
    );
    return invoke("viewer_document_save_copy_binary", bytes, { headers: { "x-document-copy": metadata } });
  }
  const filename = exportName ?? name.replace(/\.([^.]+)$/, (_suffix, extension: string) => {
    if (outputExtension !== undefined) return " - copy." + outputExtension;
    const defaultExtension = slug === "taoffice-project" && extension.toLowerCase() === "mpx" ? "xml" : extension;
    if (slug === "taoffice-excel" && ["xls", "xlsb", "ods"].includes(extension.toLowerCase())) {
      return " - copy.xlsx";
    }
    if (slug === "taoffice-ppt" && ["ppt", "odp"].includes(extension.toLowerCase())) {
      return " - copy.pptx";
    }
    if (slug === "taoffice-word" && ["doc", "odt", "rtf"].includes(extension.toLowerCase())) {
      return " - copy.docx";
    }
    return ` - copy.${defaultExtension}`;
  });
  const url = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "application/octet-stream" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  document.body.appendChild(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  return Promise.resolve(filename);
}

export async function openDocumentMedia(path: string, mime: string, slug: string, version: string, maxBytes = officeOpenBytes()): Promise<MediaSourceLease> {
  if (isTauriRuntime()) {
    const { token, url } = await invoke<{ token: string; url: string }>("viewer_media_open", { path, slug, version, maxBytes });
    return { url, close: () => { void invoke("viewer_media_close", { token }).catch(() => {}); } };
  }
  const data = await readModuleDocument(path, slug, version, maxBytes);
  const url = URL.createObjectURL(data.slice(0, data.size, mime));
  return { url, close: () => URL.revokeObjectURL(url) };
}
