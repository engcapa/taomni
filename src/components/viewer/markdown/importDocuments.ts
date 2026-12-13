import { invoke } from "@tauri-apps/api/core";
import { viewerReadBytes, viewerReadText } from "../../../lib/viewer";
import { markdownBasename } from "../../../lib/markdownAssets";
import { localCreateEntry } from "../../../lib/explorer";
import { openFile } from "../../../lib/openFile";
import { serializeTable } from "./markdownModel";

export const MAX_IMPORT_OUTPUT_BYTES = 4 * 1024 * 1024;
const MAX_UNIQUE_NAME_ATTEMPTS = 50;
const textEncoder = new TextEncoder();

export const importExtensions = [
  "md", "markdown", "mdown", "txt", "log", "html", "htm", "docx", "pdf", "drawio",
  "png", "jpg", "jpeg", "gif", "webp", "csv", "tsv", "json", "xml", "yaml", "yml",
];

const SUPPORTED_IMAGE_MIMES = new Set(["image/png", "image/jpeg", "image/gif", "image/webp"]);
const CONTROL_CHARS_RE = /[\u0000-\u001f\u007f]/g;
const SCHEME_PREFIX_RE = /^[a-z][\w+.-]*:/i;

/** Extract lowercase extension strictly from the basename; rejects extensionless names and dotfiles like ".md". */
export function extractImportExtension(path: string): string | null {
  const base = markdownBasename(path).trim();
  if (!base) return null;
  const dot = base.lastIndexOf(".");
  if (dot <= 0 || dot === base.length - 1) return null;
  return base.slice(dot + 1).toLowerCase();
}

export const canImport = (path: string) => {
  const ext = extractImportExtension(path);
  return ext !== null && importExtensions.includes(ext);
};

function utf8ByteLength(text: string): number {
  return textEncoder.encode(text).length;
}

function escapeMarkdownBrackets(text: string): string {
  return text
    .replace(/\r?\n/g, " ")
    .replace(/\\/g, "\\\\")
    .replace(/\[/g, "\\[")
    .replace(/\]/g, "\\]");
}

function sanitizeMarkdownDestination(url: string): string {
  return url
    .replace(CONTROL_CHARS_RE, "")
    .trim()
    .replace(/</g, "%3C")
    .replace(/>/g, "%3E");
}

function matchesImageSignature(mime: string, bytes: Uint8Array): boolean {
  if (mime === "image/png") {
    return bytes.length >= 8
      && bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47
      && bytes[4] === 0x0d && bytes[5] === 0x0a && bytes[6] === 0x1a && bytes[7] === 0x0a;
  }
  if (mime === "image/jpeg") {
    return bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff;
  }
  if (mime === "image/gif") {
    return bytes.length >= 6
      && bytes[0] === 0x47 && bytes[1] === 0x49 && bytes[2] === 0x46 && bytes[3] === 0x38
      && (bytes[4] === 0x37 || bytes[4] === 0x39) && bytes[5] === 0x61;
  }
  if (mime === "image/webp") {
    return bytes.length >= 12
      && bytes[0] === 0x52 && bytes[1] === 0x49 && bytes[2] === 0x46 && bytes[3] === 0x46
      && bytes[8] === 0x57 && bytes[9] === 0x45 && bytes[10] === 0x42 && bytes[11] === 0x50;
  }
  return false;
}

function validateInlineImageDataUrl(url: string, maxDecodedBytes: number): string | null {
  const match = /^data:(image\/(?:png|jpeg|gif|webp));base64,([A-Za-z0-9+/=\s]+)$/i.exec(url);
  if (!match) return null;
  const mime = match[1].toLowerCase();
  if (!SUPPORTED_IMAGE_MIMES.has(mime)) return null;
  const b64 = match[2].replace(/\s+/g, "");
  if (!b64 || b64.length % 4 !== 0 || !/^[A-Za-z0-9+/]+={0,2}$/.test(b64)) return null;
  const padding = b64.endsWith("==") ? 2 : b64.endsWith("=") ? 1 : 0;
  const estimatedBytes = Math.floor((b64.length * 3) / 4) - padding;
  if (estimatedBytes <= 0 || estimatedBytes > maxDecodedBytes) return null;

  try {
    const binary = atob(b64);
    if (binary.length > maxDecodedBytes) return null;
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    if (!matchesImageSignature(mime, bytes)) return null;
    return `data:${mime};base64,${b64}`;
  } catch {
    return null;
  }
}

function sanitizeHtmlUrl(rawUrl: string, kind: "link" | "image"): string | null {
  const trimmed = rawUrl.trim();
  if (!trimmed) return null;
  // Normalize control characters and whitespace before scheme inspection to catch obfuscated protocols like "java\tscript:".
  const compact = trimmed.replace(/[\u0000-\u0020\u007f]+/g, "");
  if (!compact) return null;
  if (CONTROL_CHARS_RE.test(trimmed)) {
    // Reject embedded control characters outright (e.g. "java\tscript:", "file:\x00//").
    return null;
  }

  if (SCHEME_PREFIX_RE.test(compact)) {
    if (/^data:/i.test(compact)) {
      if (kind !== "image") return null;
      return validateInlineImageDataUrl(trimmed, MAX_IMPORT_OUTPUT_BYTES);
    }
    if (kind === "link" && /^(?:https?:|mailto:)/i.test(compact)) {
      return sanitizeMarkdownDestination(trimmed);
    }
    if (kind === "image" && /^https?:/i.test(compact)) {
      return sanitizeMarkdownDestination(trimmed);
    }
    return null;
  }

  // Reject protocol-relative network URLs (//host/...) in imports; allow relative paths and #anchors.
  if (compact.startsWith("//")) return null;
  return sanitizeMarkdownDestination(trimmed);
}

function fence(text: string, language = "") {
  const marker = "~".repeat(1 + Math.max(2, ...Array.from(text.matchAll(/~+/g), (match) => match[0].length)));
  return marker + language + "\n" + text.trimEnd() + "\n" + marker;
}

function table(rows: string[][]) {
  if (!rows.length) return "";
  return "\n\n" + serializeTable({ rows, align: [] }) + "\n\n";
}

export function htmlToMarkdown(html: string) {
  // Inert template content never loads remote images or executes embedded scripts.
  const template = document.createElement("template");
  template.innerHTML = html;
  const walk = (node: Node): string => {
    if (node.nodeType === Node.TEXT_NODE) return node.textContent?.replace(/\s+/g, " ") ?? "";
    if (!(node instanceof Element)) return "";
    const tag = node.localName;
    if (["script", "style", "noscript", "iframe", "object", "svg", "title", "head"].includes(tag)) return "";
    if (tag === "pre") return "\n\n" + fence(node.textContent ?? "") + "\n\n";
    if (tag === "table") {
      return table(Array.from(node.querySelectorAll("tr"), (row) =>
        Array.from(row.querySelectorAll("td,th"), (cell) => cell.textContent?.trim() ?? ""),
      ));
    }
    const content = Array.from(node.childNodes, walk).join("");
    if (/^h[1-6]$/.test(tag)) return "\n\n" + "#".repeat(Number(tag[1])) + " " + content + "\n\n";
    if (tag === "br") return "  \n";
    if (tag === "li") return "\n- " + content.trim();
    if (tag === "strong" || tag === "b") return "**" + content + "**";
    if (tag === "em" || tag === "i") return "*" + content + "*";
    if (tag === "blockquote") return "\n\n> " + content.trim().replace(/\n/g, "\n> ") + "\n\n";
    if (tag === "a") {
      const safeUrl = sanitizeHtmlUrl(node.getAttribute("href") ?? "", "link");
      const escapedLabel = escapeMarkdownBrackets(content);
      if (!safeUrl) return escapedLabel;
      return `[${escapedLabel}](<${safeUrl}>)`;
    }
    if (tag === "img") {
      const alt = escapeMarkdownBrackets(node.getAttribute("alt") ?? "");
      const safeUrl = sanitizeHtmlUrl(node.getAttribute("src") ?? "", "image");
      if (!safeUrl) return alt;
      return `![${alt}](<${safeUrl}>)`;
    }
    return ["p", "section", "article", "div", "ul", "ol"].includes(tag) ? "\n\n" + content.trim() + "\n\n" : content;
  };
  return Array.from(template.content.childNodes, walk).join("").trim().replace(/\n{3,}/g, "\n\n");
}

async function wordToMarkdown(bytes: Uint8Array) {
  const { unzipSync, strFromU8 } = await import("fflate");
  const file = unzipSync(bytes, {
    filter: (entry) => entry.name === "word/document.xml" && entry.originalSize <= 16 * 1024 * 1024,
  })["word/document.xml"];
  const xml = file && strFromU8(file);
  if (!xml) throw new Error("Missing word/document.xml");
  const doc = new DOMParser().parseFromString(xml, "application/xml");
  const body = doc.getElementsByTagNameNS("*", "body")[0];
  if (!body) throw new Error("Invalid Word document");
  const text = (el: Element) => Array.from(el.getElementsByTagNameNS("*", "t"), (t) => t.textContent).join("");
  return Array.from(body.children, (el) => {
    if (el.localName === "tbl") {
      return table(Array.from(el.getElementsByTagNameNS("*", "tr"), (row) =>
        Array.from(row.getElementsByTagNameNS("*", "tc"), text),
      ));
    }
    const style = el.getElementsByTagNameNS("*", "pStyle")[0]?.getAttribute("w:val");
    const level = /^Heading([1-6])$/i.exec(style ?? "");
    return (level ? "#".repeat(Number(level[1])) + " " : "") + text(el);
  }).filter(Boolean).join("\n\n");
}

async function convert(path: string, remainingBytes: number) {
  const ext = extractImportExtension(path);
  if (!ext || !importExtensions.includes(ext)) throw new Error("Unsupported file " + path);
  if (ext === "pdf") return invoke<string>("viewer_import_pdf", { path });
  if (ext === "docx" || /^(png|gif|jpeg|jpg|webp)$/.test(ext)) {
    const data = await viewerReadBytes(path);
    const bytes = new Uint8Array(data.bytes);
    if (ext === "docx") return wordToMarkdown(bytes);
    const mime = `image/${ext === "jpg" ? "jpeg" : ext}`;
    if (!matchesImageSignature(mime, bytes)) {
      throw new Error(`Invalid image signature for ${markdownBasename(path)}`);
    }
    const escapedAlt = escapeMarkdownBrackets(markdownBasename(path));
    const base64Len = Math.ceil(bytes.length / 3) * 4;
    const prefix = `![${escapedAlt}](data:${mime};base64,`;
    const projectedBytes = utf8ByteLength(prefix) + base64Len + 1;
    if (projectedBytes > remainingBytes) {
      throw new Error(`Imported Markdown exceeds ${MAX_IMPORT_OUTPUT_BYTES} byte limit`);
    }
    let binary = "";
    for (let i = 0; i < bytes.length; i += 8192) {
      binary += String.fromCharCode(...bytes.subarray(i, i + 8192));
    }
    return `${prefix}${btoa(binary)})`;
  }
  const { content, truncated } = await viewerReadText(path);
  if (truncated) throw new Error("File too large " + path);
  if (ext === "html" || ext === "htm") return htmlToMarkdown(content);
  if (ext === "drawio") {
    const { parseDrawio } = await import("./drawioCodec");
    const { drawioToMarkdown } = await import("./drawioImport");
    return drawioToMarkdown(parseDrawio(content), "diagram");
  }
  if (/^(xml|json|yaml|yml|csv|tsv|log)$/.test(ext)) return fence(content, ext);
  return content;
}

export async function importMarkdown(paths: string[], maxOutputBytes = MAX_IMPORT_OUTPUT_BYTES) {
  if (paths.length === 0) throw new Error("No files selected for import");
  const separator = "\n\n---\n\n";
  const separatorBytes = utf8ByteLength(separator);
  const sections: string[] = [];
  let totalBytes = 0;

  for (let i = 0; i < paths.length; i++) {
    const path = paths[i];
    const header = paths.length > 1 ? `## ${markdownBasename(path)}\n\n` : "";
    const overhead = utf8ByteLength(header) + (i > 0 ? separatorBytes : 0);
    if (totalBytes + overhead > maxOutputBytes) {
      throw new Error(`Imported Markdown exceeds ${maxOutputBytes} byte limit`);
    }
    const body = await convert(path, maxOutputBytes - totalBytes - overhead);
    if (!body.trim()) throw new Error("No readable content in " + path);
    const section = header + body;
    const addedBytes = utf8ByteLength(section) + (i > 0 ? separatorBytes : 0);
    if (totalBytes + addedBytes > maxOutputBytes) {
      throw new Error(`Imported Markdown exceeds ${maxOutputBytes} byte limit`);
    }
    totalBytes += addedBytes;
    sections.push(section);
  }
  return sections.join(separator);
}

function isAlreadyExistsError(error: unknown): boolean {
  if (error && typeof error === "object" && "code" in error && (error as { code?: unknown }).code === "already_exists") {
    return true;
  }
  const message = error instanceof Error ? error.message : String(error);
  return /(?:^|\b)already_exists\b/i.test(message);
}

export function buildImportFileName(firstPath: string, merged: boolean, attempt = 1): string {
  const base = markdownBasename(firstPath).trim();
  const dot = base.lastIndexOf(".");
  const rawStem = dot > 0 ? base.slice(0, dot) : base;
  const stem = rawStem || "document";
  const suffix = merged ? "-merged" : "-import";
  return attempt <= 1 ? `${stem}${suffix}.md` : `${stem}${suffix}-${attempt}.md`;
}

export async function generateMarkdown(
  paths: string[],
  directory: string,
  options?: { customBaseName?: string; maxAttempts?: number },
): Promise<string> {
  const content = await importMarkdown(paths);
  const encoded = textEncoder.encode(content);
  if (encoded.length === 0 || encoded.length > MAX_IMPORT_OUTPUT_BYTES) {
    throw new Error(`Imported Markdown must be between 1 byte and ${MAX_IMPORT_OUTPUT_BYTES} bytes`);
  }

  const merged = paths.length > 1;
  const customBase = options?.customBaseName?.trim();
  const maxAttempts = Math.max(1, options?.maxAttempts ?? MAX_UNIQUE_NAME_ATTEMPTS);

  for (let attempt = 1; attempt <= maxAttempts; attempt++) {
    const candidate = customBase
      ? (attempt === 1
        ? (customBase.toLowerCase().endsWith(".md") ? customBase : `${customBase}.md`)
        : `${customBase.replace(/\.md$/i, "")}-${attempt}.md`)
      : buildImportFileName(paths[0], merged, attempt);
    try {
      const createdPath = await localCreateEntry(directory, candidate, false, encoded);
      await openFile(createdPath, { context: "explorer", mode: "taomni" });
      return createdPath;
    } catch (error) {
      if (isAlreadyExistsError(error) && attempt < maxAttempts) {
        continue;
      }
      if (isAlreadyExistsError(error)) {
        throw new Error(`Could not create unique Markdown file after ${maxAttempts} attempts; choose a different name`);
      }
      throw error;
    }
  }
  throw new Error("Could not create Markdown import file");
}
