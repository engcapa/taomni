export const MAX_XML_BYTES = 8 * 1024 * 1024;

export const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
export const encoder = new TextEncoder();
export const RELATIONSHIPS = "http://schemas.openxmlformats.org/package/2006/relationships";
export const CONTENT_TYPES = "http://schemas.openxmlformats.org/package/2006/content-types";
export const PRESENTATION_NS = new Set([
  "http://schemas.openxmlformats.org/presentationml/2006/main",
  "http://purl.oclc.org/ooxml/presentationml/main",
]);
export const DOC_RELATIONSHIPS = [
  "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
  "http://purl.oclc.org/ooxml/officeDocument/relationships",
];

export function invalidPackage() {
  return new Error("Open a valid PowerPoint PPTX package.");
}

export function parseXml(bytes, root, namespaces) {
  if (!bytes?.length || bytes.length > MAX_XML_BYTES) throw invalidPackage();
  const xml = decoder.decode(bytes);
  if (/<!DOCTYPE/iu.test(xml)) throw new Error("Presentation XML cannot declare a document type.");
  const document = new DOMParser().parseFromString(xml, "application/xml");
  const element = document.documentElement;
  if (element?.localName !== root || !namespaces.includes(element.namespaceURI)) throw invalidPackage();
  return element;
}

export function relationships(parts, file) {
  return parseXml(parts[file], "Relationships", [RELATIONSHIPS]);
}

export function targetPath(base, relative, mode) {
  if (!relative || (mode && mode !== "Internal") || /[:?#\\\u0000-\u0020]/u.test(relative) || relative.startsWith("//")) return null;
  const root = relative.startsWith("/") ? [] : base.split("/").slice(0, -1);
  for (const segment of relative.replace(/^\//u, "").split("/")) {
    if (!segment || segment === ".") continue;
    if (segment === "..") {
      if (!root.length) return null;
      root.pop();
    } else {
      try {
        const decoded = decodeURIComponent(segment);
        if (decoded === "." || decoded === ".." || /[:?#/\\%\u0000-\u001f]/u.test(decoded)) return null;
      } catch {
        return null;
      }
      root.push(segment);
    }
  }
  return root.join("/") || null;
}

export function relationshipPart(path) {
  const index = path.lastIndexOf("/") + 1;
  return path.slice(0, index) + "_rels/" + path.slice(index) + ".rels";
}

export function relationshipOwner(path) {
  return path.replace(/(?:^|\/)_rels\/([^/]+)\.rels$/u, "/$1").replace(/^\//u, "");
}

export function checkedRelationships(root) {
  const result = new Map();
  for (const link of root.children) {
    if (link.namespaceURI !== RELATIONSHIPS || link.localName !== "Relationship") throw invalidPackage();
    const id = link.getAttribute("Id");
    if (!id || result.has(id)) throw invalidPackage();
    result.set(id, link);
  }
  return result;
}

export function internalTarget(owner, link, type) {
  if (!link || !DOC_RELATIONSHIPS.some((namespace) => link.getAttribute("Type") === namespace + "/" + type)) return null;
  return targetPath(owner, link.getAttribute("Target"), link.getAttribute("TargetMode"));
}
