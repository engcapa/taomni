import { invoke } from "@tauri-apps/api/core";
import { viewerReadBytes, viewerReadText } from "../../../lib/viewer";
import { markdownBasename } from "../../../lib/markdownAssets";
import { localCreateEntry } from "../../../lib/explorer";
import { openFile } from "../../../lib/openFile";
import { serializeTable } from "./markdownModel";

export const importExtensions = ["md", "markdown", "mdown", "txt", "log", "html", "htm", "docx", "pdf", "drawio",
  "png", "jpg", "jpeg", "gif", "webp", "csv", "tsv", "json", "xml", "yaml", "yml"];
export const canImport = (path: string) => importExtensions.includes(path.split(".").pop()!.toLowerCase());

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
    if (["script","style","noscript","iframe","object","svg","title","head"].includes(tag)) return "";
    if (tag === "pre") return "\n\n" + fence(node.textContent ?? "") + "\n\n";
    if (tag === "table") return table(Array.from(node.querySelectorAll("tr"), row =>
      Array.from(row.querySelectorAll("td,th"), cell => cell.textContent?.trim() ?? "")));
    const content = Array.from(node.childNodes, walk).join("");
    if (/^h[1-6]$/.test(tag)) return "\n\n" + "#".repeat(Number(tag[1])) + " " + content + "\n\n";
    if (tag === "br") return "  \n";
    if (tag === "li") return "\n- " + content.trim();
    if (tag === "strong" || tag === "b") return "**" + content + "**";
    if (tag === "em" || tag === "i") return "*" + content + "*";
    if (tag === "blockquote") return "\n\n> " + content.trim().replace(/\n/g, "\n> ") + "\n\n";
    if (tag === "a" || tag === "img") {
      const url = node.getAttribute(tag === "a" ? "href" : "src") ?? "";
      if (/^(?:javascript|vbscript|file):/i.test(url.trim()) ||
        (/^data:/i.test(url) && !/^data:image\/(?:png|jpeg|gif|webp);base64,/i.test(url))) return content;
      return (tag === "a" ? "[" + content : "![" + (node.getAttribute("alt") ?? "")) + "](<" + url.replace(/>/g,"%3E") + ">)";
    }
    return ["p","section","article","div","ul","ol"].includes(tag) ? "\n\n" + content.trim() + "\n\n" : content;
  };
  return Array.from(template.content.childNodes, walk).join("").trim().replace(/\n{3,}/g, "\n\n");
}

async function wordToMarkdown(bytes: Uint8Array) {
  const { unzipSync, strFromU8 } = await import("fflate");
  const file = unzipSync(bytes, { filter: (entry) => entry.name === "word/document.xml" && entry.originalSize <= 16 * 1024 * 1024 })["word/document.xml"];
  const xml = file && strFromU8(file);
  if (!xml) throw new Error("Missing word/document.xml");
  const doc = new DOMParser().parseFromString(xml, "application/xml");
  const body = doc.getElementsByTagNameNS("*", "body")[0];
  if (!body) throw new Error("Invalid Word document");
  const text = (el: Element) => Array.from(el.getElementsByTagNameNS("*","t"), t => t.textContent).join("");
  return Array.from(body.children, el => {
    if (el.localName === "tbl") return table(Array.from(el.getElementsByTagNameNS("*", "tr"), row =>
      Array.from(row.getElementsByTagNameNS("*", "tc"), text)));
    const style = el.getElementsByTagNameNS("*","pStyle")[0]?.getAttribute("w:val");
    const level = /^Heading([1-6])$/i.exec(style ?? "");
    return (level ? "#".repeat(Number(level[1])) + " " : "") + text(el);
  }).filter(Boolean).join("\n\n");
}

async function convert(path: string) {
  const ext = path.split(".").pop()!.toLowerCase();
  if (!canImport(path)) throw new Error("Unsupported file " + path);
  if (ext === "pdf") return invoke<string>("viewer_import_pdf", { path });
  if (ext === "docx" || /^(png|gif|jpeg|jpg|webp)$/.test(ext)) {
    const data = await viewerReadBytes(path);
    const bytes = new Uint8Array(data.bytes);
    if (ext === "docx") return wordToMarkdown(bytes);
    let binary = "";
    for (let i = 0; i < bytes.length; i += 8192) binary += String.fromCharCode(...bytes.subarray(i, i + 8192));
    return "![" + markdownBasename(path) + "](data:image/" + (ext === "jpg" ? "jpeg" : ext) + ";base64," + btoa(binary) + ")";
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

export async function importMarkdown(paths: string[]) {
  const sections: string[] = [];
  for (const path of paths) {
    const body = await convert(path);
    if (!body.trim()) throw new Error("No readable content in " + path);
    sections.push((paths.length > 1 ? "## " + markdownBasename(path) + "\n\n" : "") + body);
  }
  return sections.join("\n\n---\n\n");
}

export async function generateMarkdown(paths: string[], directory: string) {
  const content = await importMarkdown(paths);
  const name = markdownBasename(paths[0]).replace(/\.[^.]+$/, "") + (paths.length > 1 ? "-merged.md" : "-import.md");
  const path = await localCreateEntry(directory, name, false, new TextEncoder().encode(content));
  await openFile(path, { context: "explorer", mode: "taomni" });
}
