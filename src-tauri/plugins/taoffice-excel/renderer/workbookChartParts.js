import { SaxesParser } from "saxes";

const office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const relationships = "http://schemas.openxmlformats.org/package/2006/relationships";
const spreadsheet = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const types = "http://schemas.openxmlformats.org/package/2006/content-types";
const drawing = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const graphic = "http://schemas.openxmlformats.org/drawingml/2006/main";
const chart = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const decoder = new TextDecoder("utf-8", { fatal: true });
const encoder = new TextEncoder();

function xmlText(value) {
  return String(value).replace(/[\u0000-\u0008\u000B\u000C\u000E-\u001F\uFFFE\uFFFF]/gu, "").replace(/[<>&"']/gu, (char) => ({
    "<": "&lt;", ">": "&gt;", "&": "&amp;", '"': "&quot;", "'": "&apos;",
  })[char]);
}

function readPart(bytes, local, uri, initial) {
  const xml = bytes ? decoder.decode(bytes) : initial;
  if (!xml) throw new Error("A workbook drawing part is missing.");
  const parser = new SaxesParser({ xmlns: true });
  const tags = [];
  let depth = 0;
  let start, openingEnd, closingStart, root;
  parser.on("doctype", () => { throw new Error("A workbook drawing cannot declare a document type."); });
  parser.on("opentagstart", () => { start = xml.lastIndexOf("<", parser.position - 1); });
  parser.on("opentag", (tag) => {
    if (depth === 0) {
      if (tag.local !== local || tag.uri !== uri) throw new Error("This workbook drawing format is unsupported.");
      root = tag;
      openingEnd = parser.position;
    } else {
      tags.push({ tag, depth, start });
    }
    depth++;
  });
  parser.on("closetag", () => {
    if (--depth === 0) closingStart = xml.lastIndexOf("</", parser.position);
  });
  parser.write(xml).close();
  return { tags, insert(content, offset) {
    return encoder.encode(xml.slice(0, offset) + content + xml.slice(offset));
  }, append(content) {
    if (root.isSelfClosing) {
      return encoder.encode(xml.slice(0, openingEnd - 2) + ">" + content + "</" + root.name + ">" + xml.slice(openingEnd));
    }
    return encoder.encode(xml.slice(0, closingStart) + content + xml.slice(closingStart));
  } };
}

const attribute = (tag, name, uri = "") => Object.values(tag.attributes)
  .find((entry) => entry.local === name && entry.uri === uri)?.value;

function nextNumber(values) {
  const used = new Set(values);
  let id = 1;
  while (used.has(id)) id++;
  return id;
}

function relationPart(part) {
  const index = part.lastIndexOf("/");
  return part.slice(0, index + 1) + "_rels/" + part.slice(index + 1) + ".rels";
}

function newPart(parts, folder, prefix) {
  const pattern = new RegExp("^xl/" + folder + "/" + prefix + "(\\d+)\\.xml$", "iu");
  const used = Object.keys(parts).flatMap((name) => {
    const match = pattern.exec(name);
    return match ? [Number(match[1])] : [];
  });
  return "xl/" + folder + "/" + prefix + nextNumber(used) + ".xml";
}

function relationshipList(bytes) {
  return readPart(bytes, "Relationships", relationships, '<Relationships xmlns="' + relationships + '"/>');
}

function appendRelationship(part, kind, target) {
  const existing = part.tags.filter(({ depth }) => depth === 1).map(({ tag }) => attribute(tag, "Id"));
  const id = "rId" + nextNumber(existing.filter((value) => /^rId\d+$/u.test(value)).map((value) => Number(value.slice(3))));
  return { id, bytes: part.append('<Relationship xmlns="' + relationships + '" Id="' + id + '" Type="'
    + office + "/" + kind + '" Target="' + xmlText(target) + '"/>') };
}

function attachDrawing(parts, sheetPart, contentTypes) {
  const sheet = readPart(parts[sheetPart], "worksheet", spreadsheet);
  const entries = sheet.tags.filter(({ tag, depth }) => depth === 1 && tag.local === "drawing" && tag.uri === spreadsheet);
  if (entries.length > 1) throw new Error("The worksheet has more than one drawing part.");
  const relPart = relationPart(sheetPart);
  const rels = relationshipList(parts[relPart]);
  if (entries.length) {
    const id = attribute(entries[0].tag, "id", office);
    const rel = id && rels.tags.find(({ tag, depth }) => depth === 1 && tag.uri === relationships
      && tag.local === "Relationship" && attribute(tag, "Id") === id
      && attribute(tag, "Type") === office + "/drawing" && !attribute(tag, "TargetMode"));
    const target = rel && attribute(rel.tag, "Target");
    const path = target?.replace(/^\.\.\/drawings\//u, "xl/drawings/").replace(/^\//u, "");
    if (!path || !/^xl\/drawings\/[^/]+\.xml$/u.test(path) || !parts[path]) {
      throw new Error("The worksheet drawing relationship could not be resolved.");
    }
    return path;
  }
  const path = newPart(parts, "drawings", "drawing");
  const { id, bytes } = appendRelationship(rels, "drawing", "../drawings/" + path.split("/").at(-1));
  parts[relPart] = bytes;
  const element = '<drawing xmlns="' + spreadsheet + '" xmlns:r="' + office + '" r:id="' + id + '"/>';
  // The spreadsheet schema places drawing before legacy drawings and the final extension list.
  const following = new Set(["legacyDrawing", "legacyDrawingHF", "drawingHF", "picture", "oleObjects", "controls",
    "webPublishItems", "tableParts", "extLst"]);
  const boundary = sheet.tags.find(({ tag, depth }) => depth === 1 && tag.uri === spreadsheet && following.has(tag.local));
  parts[sheetPart] = boundary ? sheet.insert(element, boundary.start) : sheet.append(element);
  contentTypes.push(override(path, "application/vnd.openxmlformats-officedocument.drawing+xml"));
  return path;
}

function override(part, mime) {
  return '<Override xmlns="' + types + '" PartName="/' + xmlText(part) + '" ContentType="' + mime + '"/>';
}

function anchorPoint(kind, point) {
  return "<xdr:" + kind + "><xdr:col>" + point.column + "</xdr:col><xdr:colOff>0</xdr:colOff>"
    + "<xdr:row>" + point.row + "</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:" + kind + ">";
}

function drawingAnchor(frame, rel, id) {
  return '<xdr:twoCellAnchor xmlns:xdr="' + drawing + '" xmlns:a="' + graphic
    + '" xmlns:c="' + chart + '" xmlns:r="' + office + '" editAs="oneCell">'
    + anchorPoint("from", frame.start) + anchorPoint("to", frame.end)
    + '<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="' + id + '" name="Chart ' + id
    + '"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm>'
    + '<a:graphic><a:graphicData uri="' + chart + '"><c:chart r:id="' + rel
    + '"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor>';
}

function valueReference(type, formula, values) {
  const numeric = type === "num";
  const points = values.map((value, index) => value === null ? "" :
    '<c:pt idx="' + index + '"><c:v>' + xmlText(value) + "</c:v></c:pt>").join("");
  return "<c:" + type + "Ref><c:f>" + xmlText(formula) + "</c:f><c:" + type + "Cache>"
    + (numeric ? "<c:formatCode>General</c:formatCode>" : "")
    + '<c:ptCount val="' + values.length + '"/>' + points + "</c:" + type + "Cache></c:" + type + "Ref>";
}

function axes() {
  return '<c:catAx><c:axId val="1"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:axPos val="b"/>'
    + '<c:tickLblPos val="nextTo"/><c:crossAx val="2"/><c:crosses val="autoZero"/><c:auto val="1"/>'
    + '<c:lblAlgn val="ctr"/><c:lblOffset val="100"/></c:catAx>'
    + '<c:valAx><c:axId val="2"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:axPos val="l"/>'
    + '<c:majorGridlines/><c:tickLblPos val="nextTo"/><c:crossAx val="1"/><c:crosses val="autoZero"/>'
    + '<c:crossBetween val="between"/></c:valAx>';
}

function chartXml(data) {
  const series = data.series.map(({ title, titleRef, valueRef, values }, index) =>
    '<c:ser><c:idx val="' + index + '"/><c:order val="' + index + '"/><c:tx>' + valueReference("str", titleRef, [title])
    + '</c:tx><c:cat>' + valueReference("str", data.categoryRef, data.categories)
    + '</c:cat><c:val>' + valueReference("num", valueRef, values) + '</c:val></c:ser>').join("");
  return encoder.encode('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    + '<c:chartSpace xmlns:c="' + chart + '"><c:chart><c:autoTitleDeleted val="1"/><c:plotArea><c:layout/>'
    + '<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="0"/>'
    + series + '<c:axId val="1"/><c:axId val="2"/></c:barChart>' + axes() + "</c:plotArea>"
    + '<c:legend><c:legendPos val="b"/><c:overlay val="0"/></c:legend><c:plotVisOnly val="1"/>'
    + '<c:dispBlanksAs val="gap"/></c:chart></c:chartSpace>');
}

export function stageColumnChart(parts, { sheetPart, frame, data }) {
  const addedTypes = [];
  const path = attachDrawing(parts, sheetPart, addedTypes);
  const part = readPart(parts[path], "wsDr", drawing, '<xdr:wsDr xmlns:xdr="' + drawing + '"/>');
  const id = nextNumber(part.tags.filter(({ tag }) => tag.uri === drawing && tag.local === "cNvPr")
    .map(({ tag }) => Number(attribute(tag, "id"))));
  const chartPart = newPart(parts, "charts", "chart");
  const relPart = relationPart(path);
  const rels = appendRelationship(relationshipList(parts[relPart]), "chart", "../charts/" + chartPart.split("/").at(-1));
  parts[path] = part.append(drawingAnchor(frame, rels.id, id));
  parts[chartPart] = chartXml(data);
  parts[relPart] = rels.bytes;
  addedTypes.push(override(chartPart, "application/vnd.openxmlformats-officedocument.drawingml.chart+xml"));
  parts["[Content_Types].xml"] = readPart(parts["[Content_Types].xml"], "Types", types).append(addedTypes.join(""));
  return chartPart;
}

export function isColumnChart(bytes) {
  try {
    const part = readPart(bytes, "chartSpace", chart);
    return part.tags.some(({ tag }) => tag.uri === chart && tag.local === "barDir" && attribute(tag, "val") === "col");
  } catch {
    return false;
  }
}
