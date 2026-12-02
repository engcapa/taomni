const DOC_RELATIONSHIPS = [
  "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
  "http://purl.oclc.org/ooxml/officeDocument/relationships",
];
const PACKAGE_RELATIONSHIPS = "http://schemas.openxmlformats.org/package/2006/relationships";

export function inheritWordReferences(previous, current) {
  const references = new Map(previous?.map((reference) => [reference.type, reference]));
  for (const reference of current ?? []) references.set(reference.type, reference);
  return [...references.values()];
}

export function wordPageDecorationType({ titlePage, alternate, firstOfSection, pageNumber }) {
  if (titlePage && firstOfSection) return "first";
  return alternate && pageNumber % 2 === 0 ? "even" : "default";
}

export function wordSectionDecorations(model, parts) {
  const { children, child, attr } = model;
  const decoder = new TextDecoder();
  const parser = new DOMParser();
  const parsePart = (name) => parts[name] && parser.parseFromString(decoder.decode(parts[name]), "application/xml").documentElement;
  const root = parsePart("word/_rels/document.xml.rels");
  const paths = new Map();
  if (root?.localName === "Relationships" && root.namespaceURI === PACKAGE_RELATIONSHIPS) {
    for (const link of root.children) {
      const target = link.getAttribute("Target");
      const kind = link.getAttribute("Type")?.split("/").at(-1);
      if (link.namespaceURI !== PACKAGE_RELATIONSHIPS || link.localName !== "Relationship"
        || link.getAttribute("TargetMode") === "External" || !["header", "footer"].includes(kind)
        || !DOC_RELATIONSHIPS.some((ns) => link.getAttribute("Type") === ns + "/" + kind)
        || !/^(?:\/word\/)?(?:header|footer)[\w.-]*\.xml$/u.test(target ?? "")) continue;
      paths.set(link.getAttribute("Id"), target.startsWith("/") ? target.slice(1) : "word/" + target);
    }
  }
  const enabled = (setting) => !!setting && !["0", "false", "off"].includes(attr(setting, "val"));
  const alternate = enabled(child(parsePart("word/settings.xml"), "evenAndOddHeaders"));
  let preceding;
  const sections = model.sections.map((section) => {
    function refs(kind) {
      const added = children(section).filter((element) => element.localName === kind + "Reference").map((reference) => {
        const id = DOC_RELATIONSHIPS.map((ns) => reference.getAttributeNS(ns, "id")).find(Boolean);
        return { type: attr(reference, "type"), path: paths.get(id) };
      });
      return inheritWordReferences(preceding?.[kind + "Refs"], added);
    }
    preceding = { headerRefs: refs("header"), footerRefs: refs("footer"), titlePage: enabled(child(section, "titlePg")) };
    return preceding;
  });
  return { sections, alternate };
}
