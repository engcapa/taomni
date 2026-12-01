import { strToU8, zipSync } from "fflate";

const visio = "http://schemas.microsoft.com/office/visio/2012/main";
const officeRelationships = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const visioRelationships = "http://schemas.microsoft.com/visio/2010/relationships";

export function xmlText(value) {
  return String(value).replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\uFFFE\uFFFF]/gu, "")
    .replace(/[&<>"']/g, (character) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&apos;" })[character]);
}

export function cell(name, value, formula) {
  const formatted = typeof value === "number" ? Number(value.toFixed(9)) : xmlText(value);
  return '<Cell N="' + name + '" V="' + formatted + '"' + (formula ? ' F="' + formula + '"' : "") + "/>";
}

function relationshipList(entries) {
  return '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
    + entries.map(([id, type, target]) => '<Relationship Id="rId' + id + '" Type="' + visioRelationships + "/" + type
      + '" Target="' + target + '"/>').join("") + "</Relationships>";
}

export function writeVsdx(pages) {
  const parts = {
    "_rels/.rels": relationshipList([[1, "document", "visio/document.xml"]]),
    "visio/document.xml": '<VisioDocument xmlns="' + visio + '"/>',
    "visio/_rels/document.xml.rels": relationshipList([[1, "pages", "pages/pages.xml"]]),
  };
  const rels = [];
  const index = [];
  const types = [
    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>',
    '<Default Extension="xml" ContentType="application/xml"/>',
    '<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>',
    '<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>',
  ];
  for (const [i, page] of pages.entries()) {
    const id = i + 1;
    const file = "page" + id + ".xml";
    const name = xmlText(page.name);
    const sheet = cell("PageWidth", page.width) + cell("PageHeight", page.height) + cell("PageScale", 1) + cell("DrawingScale", 1);
    rels.push([id, "page", file]);
    index.push('<Page ID="' + id + '" Name="' + name + '" NameU="' + name + '"><PageSheet>' + sheet
      + '</PageSheet><Rel r:id="rId' + id + '"/></Page>');
    types.push('<Override PartName="/visio/pages/' + file + '" ContentType="application/vnd.ms-visio.page+xml"/>');
    const links = page.connects ? "<Connects>" + page.connects + "</Connects>" : "";
    parts["visio/pages/" + file] = '<PageContents xmlns="' + visio + '"><Shapes>' + page.shapes + "</Shapes>" + links + "</PageContents>";
  }
  parts["[Content_Types].xml"] = '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">\n'
    + types.join("\n") + "\n</Types>";
  parts["visio/pages/pages.xml"] = '<Pages xmlns="' + visio + '" xmlns:r="' + officeRelationships + '">' + index.join("") + "</Pages>";
  parts["visio/pages/_rels/pages.xml.rels"] = relationshipList(rels);
  return zipSync(Object.fromEntries(Object.entries(parts).map(([name, xml]) => [name, strToU8(xml)])));
}
