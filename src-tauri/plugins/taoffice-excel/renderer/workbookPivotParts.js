import { appendRelationship, attribute, newPart, nextNumber, office, override, readPart, relationPart,
  relationshipList, relationships, spreadsheet, types, workbookEncoder, xmlText } from "./workbookPackageParts.js";
import { a1Rectangle } from "./workbookSortReferences.js";
import { workbookRangeAddress } from "./workbookTables.js";

const workbookPath = "xl/workbook.xml";
const workbookRels = "xl/_rels/workbook.xml.rels";
const typePath = "[Content_Types].xml";
const contentTypePrefix = "application/vnd.openxmlformats-officedocument.spreadsheetml.";
const declaration = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';

function children(part, local, uri = spreadsheet) {
  return part.tags.filter(({ tag, depth }) => depth === 1 && tag.local === local && tag.uri === uri);
}

function packageTarget(rels, id, kind, target) {
  return children(rels, "Relationship", relationships).find(({ tag }) =>
    (!id || attribute(tag, "Id") === id) && attribute(tag, "Type") === `${office}/${kind}`
      && (!target || attribute(tag, "Target") === target) && [undefined, "Internal"].includes(attribute(tag, "TargetMode")))?.tag;
}

function resolveTarget(tag, folder, prefix) {
  const target = attribute(tag, "Target");
  const match = new RegExp(`^(?:\\.\\./|/xl/)?${folder}/(${prefix}\\d+\\.xml)$`, "u").exec(target ?? "");
  return match && `xl/${folder}/${match[1]}`;
}

function inside(outer, entry, name) {
  return entry.tag.uri === spreadsheet && entry.tag.local === name && entry.start >= outer.openingEnd && entry.end <= outer.closingStart;
}

export function readWorkbookPivots(parts, sheetParts) {
  if (!Object.keys(parts).some((path) => /^xl\/pivotTables\/pivotTable\d+\.xml$/u.test(path))) return [];
  const workbook = readPart(parts[workbookPath], "workbook", spreadsheet);
  const links = relationshipList(parts[workbookRels]);
  const caches = workbook.tags.filter(({ tag, depth }) => depth === 2 && tag.uri === spreadsheet && tag.local === "pivotCache");
  const pivots = [];
  for (const [sheetId, sheetPart] of sheetParts) {
    if (!sheetPart || !parts[relationPart(sheetPart)]) continue;
    const rels = relationshipList(parts[relationPart(sheetPart)]);
    for (const { tag } of children(rels, "Relationship", relationships)) {
      if (attribute(tag, "Type") !== `${office}/pivotTable` || ![undefined, "Internal"].includes(attribute(tag, "TargetMode"))) continue;
      const path = resolveTarget(tag, "pivotTables", "pivotTable");
      if (!path || !parts[path]) continue;
      const pivot = readPart(parts[path], "pivotTableDefinition", spreadsheet);
      const location = children(pivot, "location")[0];
      const bounds = location && a1Rectangle(attribute(location.tag, "ref"));
      if (!bounds) continue;
      const name = attribute(pivot.root.tag, "name");
      const cacheId = attribute(pivot.root.tag, "cacheId");
      const cache = caches.find(({ tag }) => attribute(tag, "cacheId") === cacheId);
      const cacheLink = cache && packageTarget(links, attribute(cache.tag, "id", office), "pivotCacheDefinition");
      const cachePath = cacheLink && resolveTarget(cacheLink, "pivotCache", "pivotCacheDefinition");
      const refresh = cachePath && parts[cachePath] && simplePivot(parts, pivot, cachePath);
      pivots.push({ path, sheetId, name, cacheId, bounds, source: refresh || null });
    }
  }
  return pivots;
}

function simplePivot(parts, pivot, cachePath) {
  if (children(pivot, "colFields").length || children(pivot, "pageFields").length || children(pivot, "filters").length
      || attribute(pivot.root.tag, "dataCaption") !== "Values" || attribute(pivot.root.tag, "showDrill") !== "0") return null;
  const row = children(pivot, "rowFields")[0];
  const data = children(pivot, "dataFields")[0];
  if (!row || !data || attribute(row.tag, "count") !== "1" || attribute(data.tag, "count") !== "1") return null;
  const rowField = pivot.tags.find((node) => inside(row, node, "field"));
  const dataField = pivot.tags.find((node) => inside(data, node, "dataField"));
  if (!rowField || !dataField || attribute(dataField.tag, "subtotal") !== "sum") return null;
  const fields = [attribute(rowField.tag, "x"), attribute(dataField.tag, "fld")];
  if (fields.some((value) => !/^\d+$/u.test(value ?? ""))) return null;
  const definition = readPart(parts[cachePath], "pivotCacheDefinition", spreadsheet);
  const source = definition.tags.find(({ tag, depth }) => depth === 2 && tag.uri === spreadsheet && tag.local === "worksheetSource");
  const range = source && a1Rectangle(attribute(source.tag, "ref"));
  if (!range || !attribute(source.tag, "sheet")) return null;
  const rels = relationshipList(parts[relationPart(cachePath)]);
  const recordLink = packageTarget(rels, attribute(definition.root.tag, "id", office), "pivotCacheRecords");
  const recordsTarget = recordLink && attribute(recordLink, "Target");
  const recordsPath = recordsTarget && /^pivotCacheRecords\d+\.xml$/u.test(recordsTarget) && `xl/pivotCache/${recordsTarget}`;
  if (!recordsPath || !parts[recordsPath]) return null;
  return { ...range, name: attribute(source.tag, "sheet"), group: Number(fields[0]), value: Number(fields[1]),
    cachePath, recordsPath, recordsId: attribute(recordLink, "Id") };
}

function newPivotLinks(parts, sheetPart) {
  const workbook = readPart(parts[workbookPath], "workbook", spreadsheet);
  const pivotCacheIds = workbook.tags.filter(({ tag }) => tag.uri === spreadsheet && tag.local === "pivotCache")
    .map(({ tag }) => Number(attribute(tag, "cacheId")));
  const cacheId = String(nextNumber(pivotCacheIds));
  const path = newPart(parts, "pivotTables", "pivotTable");
  const cachePath = newPart(parts, "pivotCache", "pivotCacheDefinition");
  const recordsPath = newPart(parts, "pivotCache", "pivotCacheRecords");
  const cacheTarget = cachePath.slice(3);
  const workbookCache = appendRelationship(relationshipList(parts[workbookRels]), "pivotCacheDefinition", cacheTarget);
  const workbookEntry = `<pivotCache xmlns="${spreadsheet}" xmlns:r="${office}" cacheId="${cacheId}" r:id="${workbookCache.id}"/>`;
  const lists = children(workbook, "pivotCaches");
  if (lists.length > 1) throw new Error("This workbook has conflicting pivot cache lists.");
  if (lists.length) parts[workbookPath] = workbook.append(workbookEntry, lists[0]);
  else {
    const after = new Set(["smartTagPr", "smartTagTypes", "webPublishing", "fileRecoveryPr", "webPublishObjects", "extLst"]);
    const following = workbook.tags.find(({ tag, depth }) => depth === 1 && tag.uri === spreadsheet && after.has(tag.local));
    const list = `<pivotCaches xmlns="${spreadsheet}">${workbookEntry}</pivotCaches>`;
    parts[workbookPath] = following ? workbook.insert(list, following.start) : workbook.append(list);
  }
  parts[workbookRels] = workbookCache.bytes;
  const sheetRelPath = relationPart(sheetPart);
  parts[sheetRelPath] = appendRelationship(relationshipList(parts[sheetRelPath]), "pivotTable", `../${path.slice(3)}`).bytes;
  parts[relationPart(path)] = appendRelationship(relationshipList(), "pivotCacheDefinition", `../${cacheTarget}`).bytes;
  const records = appendRelationship(relationshipList(), "pivotCacheRecords", recordsPath.split("/").at(-1));
  parts[relationPart(cachePath)] = records.bytes;
  const typeList = readPart(parts[typePath], "Types", types);
  parts[typePath] = typeList.append([override(path, contentTypePrefix + "pivotTable+xml"),
    override(cachePath, contentTypePrefix + "pivotCacheDefinition+xml"), override(recordsPath, contentTypePrefix + "pivotCacheRecords+xml")].join(""));
  return { path, cacheId, cachePath, recordsPath, recordsId: records.id };
}

function cacheValue({ kind, value }) {
  if (kind === "empty") return "<m/>";
  const prefix = kind === "number" ? "n" : kind === "bool" ? "b" : "s";
  const rendered = kind === "bool" ? Number(value) : value;
  return `<${prefix} v="${xmlText(rendered)}"/>`;
}

function cacheField(name, items) {
  const found = new Set(items.map(({ kind }) => kind));
  const numbers = items.filter(({ kind }) => kind === "number").map(({ value }) => value);
  const hasText = found.has("text");
  const contains = (name, test) => test ? ` ${name}="1"` : "";
  const mixed = found.size - Number(found.has("empty")) > 1;
  const flags = ` containsString="${Number(hasText)}" containsSemiMixedTypes="${Number(hasText || mixed || found.has("empty"))}"`
    + contains("containsMixedTypes", mixed) + contains("containsBlank", found.has("empty"))
    + contains("containsNumber", numbers.length > 0) + contains("containsInteger", numbers.length > 0 && numbers.every(Number.isInteger));
  return `<cacheField name="${xmlText(name)}" numFmtId="0"><sharedItems${flags} count="${items.length}">`
    + items.map(cacheValue).join("") + "</sharedItems></cacheField>";
}

function cacheDefinition(model, recordsId) {
  const fields = model.headers.map((name, index) => cacheField(name, model.items[index]));
  return `${declaration}<pivotCacheDefinition xmlns="${spreadsheet}" xmlns:r="${office}" r:id="${recordsId}"`
    + ` createdVersion="3" refreshedVersion="3" recordCount="${model.records.length}">`
    + `<cacheSource type="worksheet"><worksheetSource ref="${model.sourceRef}" sheet="${xmlText(model.sheetName)}"/></cacheSource>`
    + `<cacheFields count="${fields.length}">${fields.join("")}</cacheFields></pivotCacheDefinition>`;
}

function cacheRecords(records) {
  return `${declaration}<pivotCacheRecords xmlns="${spreadsheet}" count="${records.length}">`
    + records.map((row) => "<r>" + row.map((index) => `<x v="${index}"/>`).join("") + "</r>").join("") + "</pivotCacheRecords>";
}

function pivotDefinition(model, cacheId, bounds) {
  const fields = model.headers.map((_, index) => {
    if (index === model.group) {
      const order = model.groups.map(({ index }) => `<item x="${index}"/>`).join("");
      return '<pivotField axis="axisRow" compact="0" showAll="0" defaultSubtotal="0">'
        + `<items count="${model.groups.length + 1}">${order}<item t="default"/></items></pivotField>`;
    }
    return index === model.value ? '<pivotField dataField="1" compact="0" showAll="0"/>' : '<pivotField compact="0" showAll="0"/>';
  });
  return `${declaration}<pivotTableDefinition xmlns="${spreadsheet}" name="${xmlText(model.name)}" cacheId="${cacheId}"`
    + ' dataCaption="Values" showDrill="0" useAutoFormatting="0" outline="1" outlineData="1" compact="0" compactData="0">'
    + `<location ref="${workbookRangeAddress(bounds.start, bounds.end)}" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/>`
    + `<pivotFields count="${fields.length}">${fields.join("")}</pivotFields>`
    + `<rowFields count="1"><field x="${model.group}"/></rowFields>`
    + `<dataFields count="1"><dataField name="${xmlText(model.caption)}" fld="${model.value}" subtotal="sum" numFmtId="0"/></dataFields>`
    + '<pivotTableStyleInfo name="PivotStyleLight16" showRowHeaders="1" showColHeaders="1" showRowStripes="0" showColStripes="0" showLastColumn="1"/>'
    + '</pivotTableDefinition>';
}

export function stageWorkbookPivot(parts, model, sheetPart, bounds, existing) {
  const links = existing ? { ...existing, ...existing.source } : newPivotLinks(parts, sheetPart);
  const { path, cacheId, cachePath, recordsPath, recordsId } = links;
  parts[path] = workbookEncoder.encode(pivotDefinition(model, cacheId, bounds));
  parts[cachePath] = workbookEncoder.encode(cacheDefinition(model, recordsId));
  parts[recordsPath] = workbookEncoder.encode(cacheRecords(model.records));
  return path;
}
